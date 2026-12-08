//! Project-wide module discovery and dependency-ordered analysis (M26).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ast::{Expr, ImportRef, Module, Stmt};
use crate::control::{
    AnalysisControl, AnalysisFailure, AnalysisLimits, AnalysisOutcome, CancellationToken,
    ControlError, WorkControl,
};
use crate::diagnostics::{attach_source_ranges, Diagnostic, DiagnosticCode, RelatedLocation};
use crate::execution::{ExecutionInput, ExecutionInputError};
use crate::flow;
use crate::identity::ModuleId;
use crate::options::{AnalysisOptions, InterfacePolicy, PythonVersion};
use crate::parser::parse_checked_tokens;
use crate::resolve::resolve_imports_in_project_controlled;
use crate::typecheck::{
    check_with_imports_detailed_controlled, collect_exports_in_controlled,
    validate_static_all_controlled, verify_interface_exports_controlled, ModuleExports,
    ModuleProtocolEvidence, Type,
};
use crate::TypeMap;
use applepie_lexer::lex;
use applepie_token::Span;
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct ProjectDiagnostic {
    pub path: PathBuf,
    pub diagnostic: Diagnostic,
}

#[derive(Debug, Clone)]
pub struct FileAnalysis {
    pub path: PathBuf,
    pub module: ModuleId,
    pub types: TypeMap,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Default)]
pub struct ProjectAnalysis {
    pub files: Vec<FileAnalysis>,
    pub diagnostics: Vec<ProjectDiagnostic>,
    module_interfaces: BTreeMap<ModuleId, ModuleInterface>,
    interface_pairs: Vec<InterfacePair>,
    assumptions: Vec<DependencyAssumption>,
    contract_mismatches: Vec<ContractMismatch>,
    protocol_conformances: Vec<ProtocolConformance>,
    pub python_version: PythonVersion,
    pub interface_policy: InterfacePolicy,
}

/// Project analysis with the exact executable trees retained. Consumers can
/// inspect diagnostics but cannot replace the admitted trees or type maps.
#[derive(Debug)]
pub struct CheckedProject {
    analysis: ProjectAnalysis,
    entry: ModuleId,
    modules: BTreeMap<ModuleId, ExecutableModule>,
    type_only_exports: BTreeMap<ModuleId, BTreeSet<String>>,
    concrete: Option<crate::MonomorphizedTypes>,
}

#[derive(Debug)]
struct ExecutableModule {
    tree: Module,
    package: Option<String>,
    file_index: usize,
}

#[derive(Default)]
struct ExecutionTrees {
    entry: Option<ModuleId>,
    modules: BTreeMap<ModuleId, ExecutableModule>,
    type_only_exports: BTreeMap<ModuleId, BTreeSet<String>>,
    concrete: Option<crate::MonomorphizedTypes>,
}

impl CheckedProject {
    pub fn analysis(&self) -> &ProjectAnalysis {
        &self.analysis
    }

    pub fn entry(&self) -> &ModuleId {
        &self.entry
    }

    pub fn modules(
        &self,
    ) -> impl Iterator<
        Item = (
            &ModuleId,
            &Path,
            Result<ExecutionInput<'_>, ExecutionInputError>,
        ),
    > {
        let admitted = self.analysis.acceptance() == Acceptance::Checked;
        self.modules.iter().map(move |(id, module)| {
            let file = &self.analysis.files[module.file_index];
            let input = if let Some(concrete) = self.concrete.as_ref().filter(|_| admitted) {
                ExecutionInput::for_project_module(
                    &module.tree,
                    &file.types,
                    module.package.as_deref(),
                    &self.type_only_exports,
                    concrete,
                )
            } else {
                Err(ExecutionInputError::NotAdmitted)
            };
            (id, file.path.as_path(), input)
        })
    }
}

/// The outcome of the current checks, derived from diagnostics and assumptions.
/// This is not a proof of termination or absence of value-dependent exceptions.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Acceptance {
    Rejected,
    Checked,
    CheckedWithAssumptions,
}

impl Acceptance {
    /// Stable spelling used by the LSP analysis metadata.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::Checked => "checked",
            Self::CheckedWithAssumptions => "checkedWithAssumptions",
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum AssumptionReason {
    MissingImplementation,
    InterfaceVerificationDisabled,
}

impl AssumptionReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingImplementation => "missingImplementation",
            Self::InterfaceVerificationDisabled => "interfaceVerificationDisabled",
        }
    }
}

/// An interface contract that has no verified implementation in this analysis.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct DependencyAssumption {
    pub module: ModuleId,
    pub interface_path: PathBuf,
    pub reason: AssumptionReason,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InterfacePair {
    pub module: ModuleId,
    pub interface: PathBuf,
    pub implementation: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContractMismatch {
    pub declaration: Option<crate::identity::DeclId>,
    pub interface_path: PathBuf,
    pub interface_span: Span,
    pub implementation_path: Option<PathBuf>,
    pub implementation_span: Option<Span>,
    pub kind: ContractMismatchKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContractMismatchKind {
    MissingDeclaration(String),
    Incompatible(String),
}

#[derive(Debug, Clone, Eq, Hash, PartialEq)]
pub enum ProtocolSourceId {
    Declaration(crate::identity::DeclId),
    Module(ModuleId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemberConformance {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolConformance {
    pub source: ProtocolSourceId,
    pub protocol: crate::identity::DeclId,
    pub members: Vec<MemberConformance>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportedSymbol {
    pub ty: Type,
    pub declaration: Option<crate::identity::DeclId>,
    pub origin: ModuleId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleInterface {
    pub module: ModuleId,
    pub python_version: PythonVersion,
    exports: BTreeMap<String, ExportedSymbol>,
}

impl ModuleInterface {
    pub fn export(&self, name: &str) -> Option<&ExportedSymbol> {
        self.exports.get(name)
    }

    pub fn exports(&self) -> impl Iterator<Item = (&str, &ExportedSymbol)> {
        self.exports
            .iter()
            .map(|(name, symbol)| (name.as_str(), symbol))
    }
}

impl ProjectAnalysis {
    /// Concrete bindings and function instances across the analysed graph.
    /// Callers should check acceptance before using this table.
    pub fn monomorphized_types(
        &self,
    ) -> Result<crate::MonomorphizedTypes, crate::MonomorphizationError> {
        let maps = self
            .files
            .iter()
            .map(|file| &file.types)
            .collect::<Vec<_>>();
        crate::monomorphize(&maps)
    }

    /// Deterministic heap-capacity accounting for retaining this project
    /// result in a host cache. Collection capacities and recursively owned
    /// strings/types are included; the inline root value is excluded.
    pub fn retained_heap_bytes(&self) -> usize {
        fn path(path: &PathBuf) -> usize {
            path.capacity()
        }
        fn module(module: &ModuleId) -> usize {
            module.as_str().len()
        }
        fn declaration(declaration: &crate::identity::DeclId) -> usize {
            module(&declaration.module).saturating_add(declaration.name.capacity())
        }
        fn diagnostic(diagnostic: &Diagnostic) -> usize {
            diagnostic.retained_heap_bytes()
        }

        let files = self
            .files
            .capacity()
            .saturating_mul(std::mem::size_of::<FileAnalysis>())
            .saturating_add(self.files.iter().fold(0usize, |total, file| {
                total
                    .saturating_add(path(&file.path))
                    .saturating_add(module(&file.module))
                    .saturating_add(file.types.retained_heap_bytes())
                    .saturating_add(
                        file.diagnostics
                            .capacity()
                            .saturating_mul(std::mem::size_of::<Diagnostic>()),
                    )
                    .saturating_add(file.diagnostics.iter().fold(0usize, |subtotal, item| {
                        subtotal.saturating_add(diagnostic(item))
                    }))
            }));
        let diagnostics = self
            .diagnostics
            .capacity()
            .saturating_mul(std::mem::size_of::<ProjectDiagnostic>())
            .saturating_add(self.diagnostics.iter().fold(0usize, |total, item| {
                total
                    .saturating_add(path(&item.path))
                    .saturating_add(diagnostic(&item.diagnostic))
            }));
        let interfaces = self
            .module_interfaces
            .len()
            .saturating_mul(
                std::mem::size_of::<(ModuleId, ModuleInterface)>()
                    .saturating_add(4 * std::mem::size_of::<usize>()),
            )
            .saturating_add(self.module_interfaces.iter().fold(
                0usize,
                |total, (key, interface)| {
                    total
                        .saturating_add(module(key))
                        .saturating_add(module(&interface.module))
                        .saturating_add(
                            interface.exports.len().saturating_mul(
                                std::mem::size_of::<(String, ExportedSymbol)>()
                                    .saturating_add(4 * std::mem::size_of::<usize>()),
                            ),
                        )
                        .saturating_add(interface.exports.iter().fold(
                            0usize,
                            |subtotal, (name, symbol)| {
                                subtotal
                                    .saturating_add(name.capacity())
                                    .saturating_add(symbol.ty.retained_heap_bytes())
                                    .saturating_add(
                                        symbol.declaration.as_ref().map_or(0, declaration),
                                    )
                                    .saturating_add(module(&symbol.origin))
                            },
                        ))
                },
            ));
        let interface_pairs = self
            .interface_pairs
            .capacity()
            .saturating_mul(std::mem::size_of::<InterfacePair>())
            .saturating_add(self.interface_pairs.iter().fold(0usize, |total, pair| {
                total
                    .saturating_add(module(&pair.module))
                    .saturating_add(path(&pair.interface))
                    .saturating_add(pair.implementation.as_ref().map_or(0, path))
            }));
        let assumptions = self
            .assumptions
            .capacity()
            .saturating_mul(std::mem::size_of::<DependencyAssumption>())
            .saturating_add(self.assumptions.iter().fold(0usize, |total, assumption| {
                total
                    .saturating_add(module(&assumption.module))
                    .saturating_add(path(&assumption.interface_path))
            }));
        let mismatches = self
            .contract_mismatches
            .capacity()
            .saturating_mul(std::mem::size_of::<ContractMismatch>())
            .saturating_add(
                self.contract_mismatches
                    .iter()
                    .fold(0usize, |total, mismatch| {
                        let kind = match &mismatch.kind {
                            ContractMismatchKind::MissingDeclaration(message)
                            | ContractMismatchKind::Incompatible(message) => message.capacity(),
                        };
                        total
                            .saturating_add(mismatch.declaration.as_ref().map_or(0, declaration))
                            .saturating_add(path(&mismatch.interface_path))
                            .saturating_add(mismatch.implementation_path.as_ref().map_or(0, path))
                            .saturating_add(kind)
                    }),
            );
        let conformances = self
            .protocol_conformances
            .capacity()
            .saturating_mul(std::mem::size_of::<ProtocolConformance>())
            .saturating_add(
                self.protocol_conformances
                    .iter()
                    .fold(0usize, |total, record| {
                        let source = match &record.source {
                            ProtocolSourceId::Declaration(value) => declaration(value),
                            ProtocolSourceId::Module(value) => module(value),
                        };
                        total
                            .saturating_add(source)
                            .saturating_add(declaration(&record.protocol))
                            .saturating_add(
                                record
                                    .members
                                    .capacity()
                                    .saturating_mul(std::mem::size_of::<MemberConformance>()),
                            )
                            .saturating_add(
                                record.members.iter().fold(0usize, |subtotal, member| {
                                    subtotal.saturating_add(member.name.capacity())
                                }),
                            )
                    }),
            );
        files
            .saturating_add(diagnostics)
            .saturating_add(interfaces)
            .saturating_add(interface_pairs)
            .saturating_add(assumptions)
            .saturating_add(mismatches)
            .saturating_add(conformances)
    }

    /// Assumptions in the analysed graph, in canonical module order. Rejected
    /// analyses retain this metadata, but diagnostics take precedence.
    pub fn assumptions(&self) -> impl Iterator<Item = &DependencyAssumption> {
        self.assumptions.iter()
    }

    pub fn acceptance(&self) -> Acceptance {
        if !self.diagnostics.is_empty()
            || self.files.iter().any(|file| !file.diagnostics.is_empty())
            || (self.interface_policy == InterfacePolicy::RequireImplementations
                && !self.assumptions.is_empty())
        {
            Acceptance::Rejected
        } else if self.assumptions.is_empty() {
            Acceptance::Checked
        } else {
            Acceptance::CheckedWithAssumptions
        }
    }

    pub fn module_interface(&self, module: &ModuleId) -> Option<&ModuleInterface> {
        self.module_interfaces.get(module)
    }

    pub fn interface_pairs(&self) -> impl Iterator<Item = &InterfacePair> {
        self.interface_pairs.iter()
    }

    pub fn contract_mismatches(&self) -> impl Iterator<Item = &ContractMismatch> {
        self.contract_mismatches.iter()
    }

    pub fn protocol_conformance(
        &self,
        source: ProtocolSourceId,
        protocol: &crate::identity::DeclId,
    ) -> Option<&ProtocolConformance> {
        self.protocol_conformances
            .iter()
            .find(|record| record.source == source && &record.protocol == protocol)
    }
}

#[derive(Debug, Clone)]
pub struct ProjectOptions {
    pub source_root: Option<PathBuf>,
    pub verify_interfaces: bool,
    pub analysis_options: AnalysisOptions,
}

impl Default for ProjectOptions {
    fn default() -> Self {
        Self {
            source_root: None,
            verify_interfaces: true,
            analysis_options: AnalysisOptions::default(),
        }
    }
}

/// One direct, locally controlled ApplePie dependency from `applepie.toml`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyConfig {
    pub name: String,
    pub manifest_path: PathBuf,
    pub source_root: PathBuf,
}

/// A validated root manifest and its complete, canonical dependency graph.
///
/// The graph is intentionally private: callers can inspect the root and its
/// direct dependencies, but analysis always consumes the exact graph that was
/// validated by [`load_project_config`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectConfig {
    pub name: String,
    pub manifest_path: PathBuf,
    pub source_root: PathBuf,
    pub dependencies: Vec<DependencyConfig>,
    pub python_version: PythonVersion,
    pub require_implementations: bool,
    projects: Arc<BTreeMap<PathBuf, ConfiguredRoot>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ConfiguredRoot {
    name: String,
    manifest_path: PathBuf,
    source_root: PathBuf,
    python_version: PythonVersion,
    require_implementations: bool,
    direct_dependencies: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestFile {
    project: ManifestProject,
    #[serde(default)]
    dependencies: BTreeMap<String, ManifestDependency>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct ManifestProject {
    name: String,
    source_root: PathBuf,
    #[serde(default)]
    python_version: PythonVersion,
    #[serde(default)]
    require_implementations: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDependency {
    path: PathBuf,
}

#[derive(Debug)]
pub struct ProjectError(pub String);

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProjectError {}

fn control_project(result: Result<(), ControlError>) -> Result<(), ProjectError> {
    result.map_err(|error| ProjectError(error.to_string()))
}

fn controlled_outcome<T>(
    result: Result<T, ProjectError>,
    control: &AnalysisControl<'_>,
) -> AnalysisOutcome<T> {
    if let Some(error) = control.terminal() {
        return error.into();
    }
    match result {
        Ok(analysis) => AnalysisOutcome::Complete(analysis),
        Err(error) => AnalysisOutcome::Failed(AnalysisFailure::new(error.to_string())),
    }
}

fn legacy_project_result<T>(outcome: AnalysisOutcome<T>) -> Result<T, ProjectError> {
    match outcome {
        AnalysisOutcome::Complete(analysis) => Ok(analysis),
        AnalysisOutcome::Cancelled => Err(ProjectError(
            "analysis was cancelled before completion".to_string(),
        )),
        AnalysisOutcome::Limited(limit) => Err(ProjectError(format!(
            "analysis resource limit exceeded: {limit}"
        ))),
        AnalysisOutcome::Failed(failure) => Err(ProjectError(format!(
            "analysis failed before completion: {failure}"
        ))),
    }
}

fn read_project_source(
    path: &Path,
    control: &mut AnalysisControl<'_>,
) -> Result<String, ProjectError> {
    control_project(control.poll())?;
    let metadata = fs::metadata(path)
        .map_err(|error| ProjectError(format!("cannot stat {}: {error}", path.display())))?;
    let length = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
    control_project(control.check_source_bytes(length))?;
    fs::read_to_string(path)
        .map_err(|error| ProjectError(format!("cannot read {}: {error}", path.display())))
}

fn parse_project_source(
    source: &str,
    control: &mut AnalysisControl<'_>,
) -> Result<Result<Module, Diagnostic>, ProjectError> {
    control_project(control.register_project_source(source.len()))?;
    parse_loaded_project_source(source, control)
}

fn parse_loaded_project_source(
    source: &str,
    control: &mut AnalysisControl<'_>,
) -> Result<Result<Module, Diagnostic>, ProjectError> {
    control_project(control.checkpoint(1))?;
    let tokens = match lex(source) {
        Ok(tokens) => tokens,
        Err(error) => {
            return Ok(Err(Diagnostic::new(
                DiagnosticCode::Ap0001,
                error.kind.to_string(),
                error.span,
            )))
        }
    };
    control_project(control.checkpoint(tokens.len() as u64))?;
    Ok(parse_checked_tokens(tokens).map_err(|error| error.into_diagnostic()))
}

struct Unit {
    path: PathBuf,
    source: String,
    ast: Result<Module, Diagnostic>,
    package: Option<String>,
    allowed_roots: Option<BTreeSet<String>>,
    implementation: Option<ImplementationUnit>,
}

struct ImplementationUnit {
    path: PathBuf,
    source: String,
    ast: Result<Module, Diagnostic>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SnapshotImplementation {
    path: PathBuf,
    source: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SnapshotModule {
    path: PathBuf,
    source: String,
    package: Option<String>,
    allowed_roots: BTreeSet<String>,
    implementation: Option<SnapshotImplementation>,
}

/// An immutable configured-project input captured before semantic analysis.
///
/// It owns every selected source/interface/implementation spelling plus the
/// effective profile and focused entry. Later filesystem edits cannot change
/// an analysis executed from this value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfiguredProjectSnapshot {
    modules: BTreeMap<ModuleId, SnapshotModule>,
    known: HashSet<String>,
    entry_module: Option<ModuleId>,
    options: AnalysisOptions,
}

#[derive(Clone)]
struct SelectedModule {
    interface: PathBuf,
    implementation: Option<PathBuf>,
}

pub fn analyze_project(path: impl AsRef<Path>) -> Result<ProjectAnalysis, ProjectError> {
    analyze_project_with(path, &ProjectOptions::default())
}

/// Find the nearest `applepie.toml`, starting at a file's parent or at the
/// directory itself and walking toward the filesystem root.
pub fn discover_project_manifest(path: impl AsRef<Path>) -> Option<PathBuf> {
    let path = path.as_ref();
    let mut cursor = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()?.to_path_buf()
    };
    loop {
        let candidate = cursor.join("applepie.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !cursor.pop() {
            return None;
        }
    }
}

/// Parse and validate one locally controlled ApplePie project graph.
pub fn load_project_config(manifest: impl AsRef<Path>) -> Result<ProjectConfig, ProjectError> {
    let manifest = manifest_path(manifest.as_ref())?;
    let mut projects = BTreeMap::new();
    let mut names = BTreeMap::new();
    load_manifest_graph(&manifest, &mut projects, &mut names)?;
    let root = projects
        .get(&manifest)
        .expect("the requested manifest is loaded")
        .clone();
    let dependencies = root
        .direct_dependencies
        .iter()
        .map(|(name, path)| {
            let dependency = &projects[path];
            DependencyConfig {
                name: name.clone(),
                manifest_path: dependency.manifest_path.clone(),
                source_root: dependency.source_root.clone(),
            }
        })
        .collect();
    Ok(ProjectConfig {
        name: root.name,
        manifest_path: root.manifest_path,
        source_root: root.source_root,
        dependencies,
        python_version: root.python_version,
        require_implementations: root.require_implementations,
        projects: Arc::new(projects),
    })
}

fn manifest_path(path: &Path) -> Result<PathBuf, ProjectError> {
    let candidate = if path.is_dir() {
        path.join("applepie.toml")
    } else {
        path.to_path_buf()
    };
    candidate.canonicalize().map_err(|error| {
        ProjectError(format!(
            "cannot access manifest {}: {error}",
            candidate.display()
        ))
    })
}

fn load_manifest_graph(
    manifest: &Path,
    projects: &mut BTreeMap<PathBuf, ConfiguredRoot>,
    names: &mut BTreeMap<String, PathBuf>,
) -> Result<(), ProjectError> {
    if projects.contains_key(manifest) {
        return Ok(());
    }
    let source = fs::read_to_string(manifest)
        .map_err(|error| ProjectError(format!("cannot read {}: {error}", manifest.display())))?;
    let parsed: ManifestFile = toml::from_str(&source).map_err(|error| {
        ProjectError(format!("invalid manifest {}: {error}", manifest.display()))
    })?;
    if !valid_project_name(&parsed.project.name) {
        return Err(ProjectError(format!(
            "{}: project.name '{}' is not a valid Python identifier",
            manifest.display(),
            parsed.project.name
        )));
    }
    if parsed.project.source_root.is_absolute() {
        return Err(ProjectError(format!(
            "{}: project.source-root must be relative to the manifest",
            manifest.display()
        )));
    }
    let manifest_dir = manifest.parent().expect("canonical manifest has a parent");
    let source_root_candidate = manifest_dir.join(&parsed.project.source_root);
    let source_root = source_root_candidate.canonicalize().map_err(|error| {
        ProjectError(format!(
            "{}: cannot resolve project.source-root {}: {error}",
            manifest.display(),
            source_root_candidate.display()
        ))
    })?;
    if !source_root.is_dir() {
        return Err(ProjectError(format!(
            "{}: project.source-root {} is not a directory",
            manifest.display(),
            source_root.display()
        )));
    }
    let package = source_root.join(&parsed.project.name);
    if !has_initializer(&package) {
        return Err(ProjectError(format!(
            "{}: project.source-root must contain {}/__init__.py or __init__.pyi",
            manifest.display(),
            parsed.project.name
        )));
    }
    if let Some(previous) = names.get(&parsed.project.name) {
        if previous != manifest {
            return Err(ProjectError(format!(
                "project name '{}' is declared by both {} and {}",
                parsed.project.name,
                previous.display(),
                manifest.display()
            )));
        }
    }
    names.insert(parsed.project.name.clone(), manifest.to_path_buf());
    projects.insert(
        manifest.to_path_buf(),
        ConfiguredRoot {
            name: parsed.project.name.clone(),
            manifest_path: manifest.to_path_buf(),
            source_root,
            python_version: parsed.project.python_version,
            require_implementations: parsed.project.require_implementations,
            direct_dependencies: BTreeMap::new(),
        },
    );

    let mut direct_dependencies = BTreeMap::new();
    let mut seen_paths = BTreeSet::new();
    for (expected_name, dependency) in parsed.dependencies {
        if !valid_project_name(&expected_name) {
            return Err(ProjectError(format!(
                "{}: dependency key '{}' is not a valid Python identifier",
                manifest.display(),
                expected_name
            )));
        }
        if dependency.path.is_absolute() {
            return Err(ProjectError(format!(
                "{}: dependency '{}'.path must be relative to the manifest",
                manifest.display(),
                expected_name
            )));
        }
        let dependency_candidate = manifest_dir.join(dependency.path);
        let dependency_manifest = manifest_path(&dependency_candidate).map_err(|error| {
            ProjectError(format!(
                "{}: dependency '{}': {}",
                manifest.display(),
                expected_name,
                error
            ))
        })?;
        if !seen_paths.insert(dependency_manifest.clone()) {
            return Err(ProjectError(format!(
                "{}: multiple dependency entries resolve to {}",
                manifest.display(),
                dependency_manifest.display()
            )));
        }
        load_manifest_graph(&dependency_manifest, projects, names)?;
        let actual_name = &projects[&dependency_manifest].name;
        if actual_name != &expected_name {
            return Err(ProjectError(format!(
                "{}: dependency key '{}' does not match project.name '{}' in {}",
                manifest.display(),
                expected_name,
                actual_name,
                dependency_manifest.display()
            )));
        }
        direct_dependencies.insert(expected_name, dependency_manifest);
    }
    projects
        .get_mut(manifest)
        .expect("manifest placeholder exists")
        .direct_dependencies = direct_dependencies;
    Ok(())
}

fn valid_project_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Analyze a previously validated configured graph. `entry` may select one
/// root-project file; `None` checks the complete configured graph.
pub fn analyze_configured_project(
    config: &ProjectConfig,
    entry: Option<&Path>,
) -> Result<ProjectAnalysis, ProjectError> {
    analyze_configured_project_with_sources(config, entry, &BTreeMap::new())
}

/// Configured analysis with in-memory replacements for selected canonical
/// source paths. Language servers use this to check open, unsaved documents
/// without mutating the workspace.
pub fn analyze_configured_project_with_sources(
    config: &ProjectConfig,
    entry: Option<&Path>,
    sources: &BTreeMap<PathBuf, String>,
) -> Result<ProjectAnalysis, ProjectError> {
    analyze_configured_project_with_sources_and_options(config, entry, sources, None)
}

/// Apply an explicit run policy to a configured graph. With `None`, the root
/// manifest selects the profile and interface requirement.
pub fn analyze_configured_project_with_sources_and_options(
    config: &ProjectConfig,
    entry: Option<&Path>,
    sources: &BTreeMap<PathBuf, String>,
    override_options: Option<&AnalysisOptions>,
) -> Result<ProjectAnalysis, ProjectError> {
    legacy_project_result(analyze_configured_project_controlled(
        config,
        entry,
        sources,
        override_options,
        &AnalysisLimits::default(),
        &CancellationToken::new(),
    ))
}

/// Analyze a configured project with shared deterministic limits and
/// cooperative cancellation. No partial project is returned on interruption.
pub fn analyze_configured_project_controlled(
    config: &ProjectConfig,
    entry: Option<&Path>,
    sources: &BTreeMap<PathBuf, String>,
    override_options: Option<&AnalysisOptions>,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> AnalysisOutcome<ProjectAnalysis> {
    let mut control = match AnalysisControl::new(limits, cancellation) {
        Ok(control) => control,
        Err(failure) => return AnalysisOutcome::Failed(failure),
    };
    let result =
        capture_configured_project_inner(config, entry, sources, override_options, &mut control)
            .and_then(|snapshot| {
                analyze_configured_snapshot_inner(&snapshot, &mut control, false, None)
            });
    controlled_outcome(result, &control)
}

/// Freeze a configured graph's selected files and effective options without
/// beginning semantic analysis.
pub fn capture_configured_project(
    config: &ProjectConfig,
    entry: Option<&Path>,
    sources: &BTreeMap<PathBuf, String>,
    override_options: Option<&AnalysisOptions>,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> AnalysisOutcome<ConfiguredProjectSnapshot> {
    let mut control = match AnalysisControl::new(limits, cancellation) {
        Ok(control) => control,
        Err(failure) => return AnalysisOutcome::Failed(failure),
    };
    let result =
        capture_configured_project_inner(config, entry, sources, override_options, &mut control);
    controlled_outcome(result, &control)
}

/// Analyze a previously captured configured graph without consulting source
/// files or manifests again.
pub fn analyze_configured_snapshot(
    snapshot: &ConfiguredProjectSnapshot,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> AnalysisOutcome<ProjectAnalysis> {
    let mut control = match AnalysisControl::new(limits, cancellation) {
        Ok(control) => control,
        Err(failure) => return AnalysisOutcome::Failed(failure),
    };
    let result = analyze_configured_snapshot_inner(snapshot, &mut control, true, None);
    controlled_outcome(result, &control)
}

impl ConfiguredProjectSnapshot {
    pub fn file_count(&self) -> usize {
        self.modules
            .values()
            .map(|module| 1 + usize::from(module.implementation.is_some()))
            .sum()
    }

    pub fn source_bytes(&self) -> usize {
        self.modules
            .values()
            .map(|module| {
                module.source.len()
                    + module
                        .implementation
                        .as_ref()
                        .map_or(0, |implementation| implementation.source.len())
            })
            .sum()
    }

    /// Deterministic heap-capacity accounting for retaining this immutable
    /// snapshot. This includes source buffers and collection allocation.
    pub fn retained_heap_bytes(&self) -> usize {
        fn path(path: &PathBuf) -> usize {
            path.capacity()
        }
        let modules = self
            .modules
            .len()
            .saturating_mul(
                std::mem::size_of::<(ModuleId, SnapshotModule)>()
                    .saturating_add(4 * std::mem::size_of::<usize>()),
            )
            .saturating_add(self.modules.iter().fold(0usize, |total, (id, module)| {
                let implementation = module.implementation.as_ref().map_or(0, |value| {
                    std::mem::size_of::<SnapshotImplementation>()
                        .saturating_add(path(&value.path))
                        .saturating_add(value.source.capacity())
                });
                total
                    .saturating_add(id.as_str().len())
                    .saturating_add(path(&module.path))
                    .saturating_add(module.source.capacity())
                    .saturating_add(module.package.as_ref().map_or(0, String::capacity))
                    .saturating_add(
                        module.allowed_roots.len().saturating_mul(
                            std::mem::size_of::<String>()
                                .saturating_add(4 * std::mem::size_of::<usize>()),
                        ),
                    )
                    .saturating_add(module.allowed_roots.iter().fold(0usize, |subtotal, root| {
                        subtotal.saturating_add(root.capacity())
                    }))
                    .saturating_add(implementation)
            }));
        let known = self
            .known
            .capacity()
            .saturating_mul(std::mem::size_of::<String>().saturating_add(1))
            .saturating_add(
                self.known
                    .iter()
                    .fold(0usize, |total, name| total.saturating_add(name.capacity())),
            );
        modules
            .saturating_add(known)
            .saturating_add(self.entry_module.as_ref().map_or(0, |id| id.as_str().len()))
    }

    pub const fn options(&self) -> AnalysisOptions {
        self.options
    }

    /// Return the frozen source spelling for one implementation or interface
    /// path. Hosts can render diagnostics from the same immutable inputs the
    /// analyser consumed instead of re-reading a newer disk revision.
    pub fn source_for_path(&self, path: &Path) -> Option<&str> {
        self.modules.values().find_map(|module| {
            if module.path == path {
                return Some(module.source.as_str());
            }
            module
                .implementation
                .as_ref()
                .filter(|implementation| implementation.path == path)
                .map(|implementation| implementation.source.as_str())
        })
    }
}

fn capture_configured_project_inner(
    config: &ProjectConfig,
    entry: Option<&Path>,
    sources: &BTreeMap<PathBuf, String>,
    override_options: Option<&AnalysisOptions>,
    control: &mut AnalysisControl<'_>,
) -> Result<ConfiguredProjectSnapshot, ProjectError> {
    control_project(control.poll())?;
    let options = override_options.copied().unwrap_or(AnalysisOptions {
        python_version: config.python_version,
        interface_policy: if config.require_implementations {
            InterfacePolicy::RequireImplementations
        } else {
            InterfacePolicy::ReportAssumptions
        },
    });
    let entry = entry
        .map(|path| {
            path.canonicalize().map_err(|error| {
                ProjectError(format!("cannot access entry {}: {error}", path.display()))
            })
        })
        .transpose()?;
    if let Some(entry) = &entry {
        if !entry.starts_with(&config.source_root) {
            return Err(ProjectError(format!(
                "entry {} is outside configured root project {}",
                entry.display(),
                config.source_root.display()
            )));
        }
    }

    let mut selected = BTreeMap::new();
    let mut ownership = HashMap::new();
    for project in config.projects.values() {
        let mut candidates = Vec::new();
        discover_root(&project.source_root, &mut candidates, control)?;
        let modules = select_modules(&project.source_root, candidates)?;
        for (id, path) in modules {
            let top_level = id.as_str().split('.').next().unwrap_or_default();
            if top_level != project.name {
                return Err(ProjectError(format!(
                    "{} declares module '{}' outside canonical project root '{}'",
                    project.manifest_path.display(),
                    id,
                    project.name
                )));
            }
            if let Some(previous) = selected.insert(id.clone(), path.clone()) {
                return Err(ProjectError(format!(
                    "duplicate canonical module '{}': {}, {}",
                    id,
                    previous.interface.display(),
                    path.interface.display()
                )));
            }
            ownership.insert(id, project.manifest_path.clone());
        }
    }
    let known: HashSet<String> = selected.keys().map(|id| id.as_str().to_string()).collect();
    let mut modules = BTreeMap::new();
    for (id, selected_module) in selected {
        let owner = &config.projects[&ownership[&id]];
        let mut allowed_roots = BTreeSet::from([owner.name.clone()]);
        allowed_roots.extend(owner.direct_dependencies.keys().cloned());
        let path = selected_module.interface;
        let source = match sources.get(&path) {
            Some(source) => source.clone(),
            None => read_project_source(&path, control)?,
        };
        control_project(control.register_project_source(source.len()))?;
        let package = package_context(&id, &path);
        let implementation = selected_module
            .implementation
            .map(|implementation_path| {
                let implementation_source = match sources.get(&implementation_path) {
                    Some(source) => source.clone(),
                    None => read_project_source(&implementation_path, control)?,
                };
                control_project(control.register_project_source(implementation_source.len()))?;
                Ok(SnapshotImplementation {
                    path: implementation_path,
                    source: implementation_source,
                })
            })
            .transpose()?;
        modules.insert(
            id,
            SnapshotModule {
                path,
                source,
                package,
                allowed_roots,
                implementation,
            },
        );
    }
    let entry_module = match entry {
        Some(entry) if entry.is_file() => Some(module_name(&config.source_root, &entry)?),
        Some(entry) if entry.is_dir() => None,
        Some(entry) => {
            return Err(ProjectError(format!(
                "entry {} is neither a file nor directory",
                entry.display()
            )))
        }
        None => None,
    };
    Ok(ConfiguredProjectSnapshot {
        modules,
        known,
        entry_module,
        options,
    })
}

fn analyze_configured_snapshot_inner(
    snapshot: &ConfiguredProjectSnapshot,
    control: &mut AnalysisControl<'_>,
    register_inputs: bool,
    execution: Option<&mut ExecutionTrees>,
) -> Result<ProjectAnalysis, ProjectError> {
    control_project(control.poll())?;
    let mut units = BTreeMap::new();
    for (id, module) in &snapshot.modules {
        if register_inputs {
            control_project(control.register_project_file())?;
            control_project(control.register_project_source(module.source.len()))?;
        }
        let ast = parse_loaded_project_source(&module.source, control)?;
        let implementation = module
            .implementation
            .as_ref()
            .map(|implementation| {
                if register_inputs {
                    control_project(control.register_project_file())?;
                    control_project(control.register_project_source(implementation.source.len()))?;
                }
                let ast = parse_loaded_project_source(&implementation.source, control)?;
                Ok(ImplementationUnit {
                    path: implementation.path.clone(),
                    source: implementation.source.clone(),
                    ast,
                })
            })
            .transpose()?;
        units.insert(
            id.clone(),
            Unit {
                path: module.path.clone(),
                source: module.source.clone(),
                ast,
                package: module.package.clone(),
                allowed_roots: Some(module.allowed_roots.clone()),
                implementation,
            },
        );
    }
    analyze_units(
        units,
        snapshot.known.clone(),
        snapshot.entry_module.clone(),
        true,
        snapshot.options,
        control,
        execution,
    )
}

pub fn analyze_project_with(
    path: impl AsRef<Path>,
    options: &ProjectOptions,
) -> Result<ProjectAnalysis, ProjectError> {
    legacy_project_result(analyze_project_controlled(
        path,
        options,
        &AnalysisLimits::default(),
        &CancellationToken::new(),
    ))
}

/// Analyze an unconfigured source tree with shared deterministic limits and
/// cooperative cancellation. Loading failures are distinct from rejection.
pub fn analyze_project_controlled(
    path: impl AsRef<Path>,
    options: &ProjectOptions,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> AnalysisOutcome<ProjectAnalysis> {
    let mut control = match AnalysisControl::new(limits, cancellation) {
        Ok(control) => control,
        Err(failure) => return AnalysisOutcome::Failed(failure),
    };
    let result = analyze_project_inner(path.as_ref(), options, &mut control, None);
    controlled_outcome(result, &control)
}

fn analyze_project_inner(
    requested: &Path,
    options: &ProjectOptions,
    control: &mut AnalysisControl<'_>,
    execution: Option<&mut ExecutionTrees>,
) -> Result<ProjectAnalysis, ProjectError> {
    control_project(control.poll())?;
    if !options.verify_interfaces
        && options.analysis_options.interface_policy == InterfacePolicy::RequireImplementations
    {
        return Err(ProjectError(
            "require-implementations conflicts with disabled interface verification".into(),
        ));
    }
    let metadata = fs::metadata(requested)
        .map_err(|error| ProjectError(format!("cannot access {}: {error}", requested.display())))?;
    let root = match &options.source_root {
        Some(root) => {
            if !root.is_dir() {
                return Err(ProjectError(format!(
                    "source root {} is not a directory",
                    root.display()
                )));
            }
            root.clone()
        }
        None if metadata.is_dir() => requested.to_path_buf(),
        None => inferred_file_root(requested),
    };
    if !requested.starts_with(&root) {
        return Err(ProjectError(format!(
            "{} is outside source root {}",
            requested.display(),
            root.display()
        )));
    }

    let mut candidates = Vec::new();
    discover_root(&root, &mut candidates, control)?;
    if metadata.is_file() && !candidates.iter().any(|candidate| candidate == requested) {
        module_name(&root, requested)?;
        control_project(control.register_project_file())?;
        candidates.push(requested.to_path_buf());
    }
    candidates.sort();
    let selected = select_modules(&root, candidates)?;
    let known: HashSet<String> = selected.keys().map(|id| id.as_str().to_string()).collect();
    let mut units = BTreeMap::new();
    for (id, selected_module) in selected {
        let path = selected_module.interface;
        let source = read_project_source(&path, control)?;
        let ast = parse_project_source(&source, control)?;
        let package = package_context(&id, &path);
        let implementation = selected_module
            .implementation
            .map(|implementation_path| {
                let implementation_source = read_project_source(&implementation_path, control)?;
                let implementation_ast = parse_project_source(&implementation_source, control)?;
                Ok(ImplementationUnit {
                    path: implementation_path,
                    source: implementation_source,
                    ast: implementation_ast,
                })
            })
            .transpose()?;
        units.insert(
            id,
            Unit {
                path,
                source,
                ast,
                package,
                allowed_roots: None,
                implementation,
            },
        );
    }

    let entry = metadata
        .is_file()
        .then(|| module_name(&root, requested))
        .transpose()?;
    analyze_units(
        units,
        known,
        entry,
        options.verify_interfaces,
        options.analysis_options,
        control,
        execution,
    )
}

/// Check a file for execution, using its configured graph when available.
pub fn analyze_project_for_execution(
    entry: &Path,
    manifest: Option<&Path>,
) -> Result<CheckedProject, ProjectError> {
    let entry = entry
        .canonicalize()
        .map_err(|error| ProjectError(format!("cannot access {}: {error}", entry.display())))?;
    if !entry.is_file() || entry.extension().is_none_or(|extension| extension != "py") {
        return Err(ProjectError(format!(
            "execution entry {} must be a Python implementation file",
            entry.display()
        )));
    }
    let discovered = discover_project_manifest(&entry);
    let options = AnalysisOptions {
        interface_policy: InterfacePolicy::RequireImplementations,
        ..AnalysisOptions::default()
    };
    let limits = AnalysisLimits::default();
    let cancellation = CancellationToken::new();
    let mut control = AnalysisControl::new(&limits, &cancellation)
        .map_err(|error| ProjectError(error.to_string()))?;
    let mut execution = ExecutionTrees::default();
    let result = if let Some(manifest) = manifest.or(discovered.as_deref()) {
        let config = load_project_config(manifest)?;
        capture_configured_project_inner(
            &config,
            Some(&entry),
            &BTreeMap::new(),
            Some(&options),
            &mut control,
        )
        .and_then(|snapshot| {
            analyze_configured_snapshot_inner(&snapshot, &mut control, false, Some(&mut execution))
        })
    } else {
        let options = ProjectOptions {
            analysis_options: options,
            ..ProjectOptions::default()
        };
        analyze_project_inner(&entry, &options, &mut control, Some(&mut execution))
    };
    finish_execution_analysis(execution, result, &control)
}

/// Check a frozen configured snapshot for execution without reopening files.
pub fn analyze_snapshot_for_execution(
    snapshot: &ConfiguredProjectSnapshot,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> Result<CheckedProject, ProjectError> {
    let mut execution = ExecutionTrees::default();
    let mut control = AnalysisControl::new(limits, cancellation)
        .map_err(|error| ProjectError(error.to_string()))?;
    let result =
        analyze_configured_snapshot_inner(snapshot, &mut control, true, Some(&mut execution));
    finish_execution_analysis(execution, result, &control)
}

fn finish_execution_analysis(
    execution: ExecutionTrees,
    result: Result<ProjectAnalysis, ProjectError>,
    control: &AnalysisControl<'_>,
) -> Result<CheckedProject, ProjectError> {
    let analysis = legacy_project_result(controlled_outcome(result, control))?;
    let entry = execution
        .entry
        .ok_or_else(|| ProjectError("execution requires an entry file".into()))?;
    if analysis.acceptance() == Acceptance::Checked && !execution.modules.contains_key(&entry) {
        return Err(ProjectError(format!(
            "entry module '{entry}' has no checked implementation"
        )));
    }
    Ok(CheckedProject {
        analysis,
        entry,
        modules: execution.modules,
        type_only_exports: execution.type_only_exports,
        concrete: execution.concrete,
    })
}

fn is_interface_path(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "pyi")
}

fn validate_interface_profile(module: &Module, work: &WorkControl) -> Vec<Diagnostic> {
    fn visit(
        stmts: &[Stmt],
        in_class: bool,
        diagnostics: &mut Vec<Diagnostic>,
        work: &WorkControl,
    ) {
        for statement in stmts {
            if work.checkpoint(1).is_err() {
                return;
            }
            match statement {
                Stmt::Import { .. }
                | Stmt::FromImport { .. }
                | Stmt::TypeAlias { .. }
                | Stmt::Pass { .. } => {}
                Stmt::AnnotatedAssign {
                    target,
                    value,
                    span,
                    ..
                } => {
                    if value.is_some() {
                        diagnostics.push(Diagnostic::new(
                            DiagnosticCode::Ap1008,
                            format!(
                                "interface value '{target}' must be declared without an initializer"
                            ),
                            *span,
                        ));
                    }
                }
                Stmt::Assign {
                    target,
                    value,
                    span,
                } if !in_class && target == "__all__" => {
                    if !matches!(value, Expr::List { .. } | Expr::Tuple { .. }) {
                        diagnostics.push(Diagnostic::new(
                            DiagnosticCode::Ap1008,
                            "interface __all__ must be a constant string list or tuple",
                            *span,
                        ));
                    }
                }
                // Enum members are the sole admitted class-body assignments;
                // the ordinary validator confirms that the class is an Enum
                // and that each value is a supported constant.
                Stmt::Assign { .. } if in_class => {}
                Stmt::FunctionDef {
                    name, body, span, ..
                } => {
                    let declaration_only = matches!(
                        body.as_slice(),
                        [Stmt::ExprStmt {
                            expr: Expr::Ellipsis { .. },
                            ..
                        }] | [Stmt::Pass { .. }]
                    );
                    if !declaration_only {
                        diagnostics.push(Diagnostic::new(
                            DiagnosticCode::Ap1008,
                            format!(
                                "interface function '{name}' body must be exactly `...` or `pass`"
                            ),
                            *span,
                        ));
                    }
                }
                Stmt::ClassDef { body, .. } => visit(body, true, diagnostics, work),
                other => diagnostics.push(Diagnostic::new(
                    DiagnosticCode::Ap1008,
                    "executable statement is prohibited in an ApplePie interface file",
                    statement_span(other),
                )),
            }
        }
    }

    let mut diagnostics = Vec::new();
    visit(&module.stmts, false, &mut diagnostics, work);
    diagnostics
}

fn statement_span(statement: &Stmt) -> Span {
    match statement {
        Stmt::TypeAlias { span, .. }
        | Stmt::AnnotatedAssign { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::ChainAssign { span, .. }
        | Stmt::AugAssign { span, .. }
        | Stmt::AugTargetAssign { span, .. }
        | Stmt::UnpackAssign { span, .. }
        | Stmt::PatternAssign { span, .. }
        | Stmt::Pass { span }
        | Stmt::ScopeDecl { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Raise { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::With { span, .. }
        | Stmt::Try { span, .. }
        | Stmt::AttrAssign { span, .. }
        | Stmt::SubscriptAssign { span, .. }
        | Stmt::ExprStmt { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::FunctionDef { span, .. }
        | Stmt::ClassDef { span, .. }
        | Stmt::Import { span, .. }
        | Stmt::FromImport { span, .. } => *span,
    }
}

fn analyze_units(
    mut units: BTreeMap<ModuleId, Unit>,
    known: HashSet<String>,
    entry: Option<ModuleId>,
    verify_interfaces: bool,
    options: AnalysisOptions,
    control: &mut AnalysisControl<'_>,
    execution: Option<&mut ExecutionTrees>,
) -> Result<ProjectAnalysis, ProjectError> {
    control_project(control.checkpoint(1))?;
    let configured_roots: BTreeSet<String> = units
        .keys()
        .filter_map(|id| id.as_str().split('.').next().map(str::to_string))
        .collect();
    let work = control.work_control();
    let mut graph = build_graph(&units, &known, &work);
    control_project(work.poll())?;
    if let Some(entry) = &entry {
        let requested_modules = reachable_modules(entry, &graph, &work);
        control_project(work.poll())?;
        units.retain(|id, _| requested_modules.contains(id));
        graph.retain(|id, _| requested_modules.contains(id));
    }
    let interfaces = stabilize_interfaces(&units, &graph, &work)?;
    control_project(work.poll())?;
    control_project(control.checkpoint(units.len() as u64))?;
    let module_interfaces = public_module_interfaces(&interfaces, options.python_version, &work);
    control_project(work.poll())?;
    let interface_pairs: Vec<_> = units
        .iter()
        .filter(|(_, unit)| is_interface_path(&unit.path))
        .map(|(module, unit)| InterfacePair {
            module: module.clone(),
            interface: unit.path.clone(),
            implementation: unit
                .implementation
                .as_ref()
                .map(|implementation| implementation.path.clone()),
        })
        .collect();
    let assumptions = interface_pairs
        .iter()
        .filter_map(|pair| {
            let reason = if pair.implementation.is_none() {
                AssumptionReason::MissingImplementation
            } else if !verify_interfaces {
                AssumptionReason::InterfaceVerificationDisabled
            } else {
                return None;
            };
            Some(DependencyAssumption {
                module: pair.module.clone(),
                interface_path: pair.interface.clone(),
                reason,
            })
        })
        .collect();
    let mut contract_mismatches = Vec::new();
    let mut files = Vec::new();
    let mut project_diagnostics = Vec::new();
    let mut protocol_evidence = Vec::new();
    let implementation_context = ImplementationAnalysisContext {
        interfaces: &interfaces,
        known: &known,
        configured_roots: &configured_roots,
        verify_interfaces,
        work: &work,
    };
    for (id, unit) in &units {
        control_project(control.checkpoint(1))?;
        let (mut types, mut diagnostics) = match &unit.ast {
            Err(diagnostic) => (TypeMap::default(), vec![diagnostic.clone()]),
            Ok(module) => {
                let mut diagnostics = crate::validate::validate_controlled(module, &work);
                control_project(work.poll())?;
                let interface_file = is_interface_path(&unit.path);
                if interface_file {
                    diagnostics
                        .retain(|diagnostic| !diagnostic.message.contains("ellipsis values"));
                    diagnostics.extend(validate_interface_profile(module, &work));
                }
                if diagnostics.is_empty() {
                    diagnostics.extend(resolve_import_visibility(
                        module,
                        unit.package.as_deref(),
                        unit.allowed_roots.as_ref(),
                        &configured_roots,
                        &work,
                    ));
                    diagnostics.extend(resolve_imports_in_project_controlled(
                        module,
                        &known,
                        unit.package.as_deref(),
                        &work,
                    ));
                }
                let (imports, import_diagnostics) =
                    imports_for(module, unit.package.as_deref(), &interfaces, &work);
                diagnostics.extend(import_diagnostics);
                diagnostics.extend(validate_static_all_controlled(module, &imports, &work));
                control_project(work.poll())?;
                let mut types = TypeMap::default();
                if diagnostics.is_empty() {
                    let (type_diagnostics, type_map, evidence) =
                        check_with_imports_detailed_controlled(module, &imports, id, &work);
                    control_project(work.poll())?;
                    diagnostics.extend(type_diagnostics);
                    protocol_evidence.extend(evidence);
                    types = type_map;
                    if diagnostics.is_empty() && !interface_file {
                        diagnostics.extend(flow::check_flow_controlled(module, &work));
                        control_project(work.poll())?;
                    }
                    if diagnostics.is_empty() {
                        if let Some(interface) = interfaces.get(id) {
                            for name in interface.unresolved_export_names_controlled(&work) {
                                diagnostics.push(Diagnostic::new(
                                    DiagnosticCode::Ap2001,
                                    format!(
                                        "public declaration '{name}' contains an unresolved type"
                                    ),
                                    declaration_span(module, &name, &work).unwrap_or(Span {
                                        line: 1,
                                        col: 1,
                                        offset: 0,
                                    }),
                                ));
                            }
                        }
                    }
                }
                (types, diagnostics)
            }
        };
        attach_source_ranges(&unit.source, &mut diagnostics);
        types.attach_source_ranges(&unit.source);
        for diagnostic in &diagnostics {
            project_diagnostics.push(ProjectDiagnostic {
                path: unit.path.clone(),
                diagnostic: diagnostic.clone(),
            });
        }
        control_project(control.check_diagnostics(project_diagnostics.len()))?;
        files.push(FileAnalysis {
            path: unit.path.clone(),
            module: id.clone(),
            types,
            diagnostics,
        });
        if let Some(implementation) = &unit.implementation {
            let (mut implementation_types, mut implementation_diagnostics, mismatches) =
                analyze_implementation(id, unit, implementation, &implementation_context);
            control_project(work.poll())?;
            attach_source_ranges(&implementation.source, &mut implementation_diagnostics);
            implementation_types.attach_source_ranges(&implementation.source);
            contract_mismatches.extend(mismatches);
            for diagnostic in &implementation_diagnostics {
                project_diagnostics.push(ProjectDiagnostic {
                    path: implementation.path.clone(),
                    diagnostic: diagnostic.clone(),
                });
            }
            control_project(control.check_diagnostics(project_diagnostics.len()))?;
            files.push(FileAnalysis {
                path: implementation.path.clone(),
                module: id.clone(),
                types: implementation_types,
                diagnostics: implementation_diagnostics,
            });
        }
    }
    control_project(control.poll())?;
    let concrete = if project_diagnostics.is_empty() {
        let maps = files.iter().map(|file| &file.types).collect::<Vec<_>>();
        Some(crate::monomorphize(&maps).map_err(|error| {
            ProjectError(format!(
                "could not assign concrete types after monomorphization: {error:?}"
            ))
        })?)
    } else {
        None
    };
    if let Some(execution) = execution {
        execution.entry = entry;
        execution.concrete = concrete;
        for (module, exports) in &interfaces {
            let type_only: BTreeSet<_> = exports
                .aliases
                .keys()
                .filter(|name| {
                    !exports.values.contains_key(*name)
                        && !exports.functions.contains_key(*name)
                        && !exports.classes.contains_key(*name)
                })
                .cloned()
                .collect();
            if !type_only.is_empty() {
                execution
                    .type_only_exports
                    .insert(module.clone(), type_only);
            }
        }
        for (file_index, file) in files.iter().enumerate() {
            if is_interface_path(&file.path) {
                continue;
            }
            let unit = units
                .remove(&file.module)
                .expect("checked file has a source unit");
            let tree = match unit.implementation {
                Some(implementation) => implementation.ast,
                None => unit.ast,
            };
            if let Ok(tree) = tree {
                execution.modules.insert(
                    file.module.clone(),
                    ExecutableModule {
                        tree,
                        package: unit.package,
                        file_index,
                    },
                );
            }
        }
    }
    Ok(ProjectAnalysis {
        files,
        diagnostics: project_diagnostics,
        module_interfaces,
        interface_pairs,
        assumptions,
        contract_mismatches,
        protocol_conformances: public_protocol_conformances(protocol_evidence),
        python_version: options.python_version,
        interface_policy: options.interface_policy,
    })
}

fn public_protocol_conformances(evidence: Vec<ModuleProtocolEvidence>) -> Vec<ProtocolConformance> {
    evidence
        .into_iter()
        .filter_map(|evidence| {
            let (module, name) = evidence.protocol.rsplit_once("::")?;
            Some(ProtocolConformance {
                source: ProtocolSourceId::Module(evidence.module),
                protocol: crate::identity::DeclId::new(ModuleId::new(module), name),
                members: evidence
                    .members
                    .into_iter()
                    .map(|name| MemberConformance { name })
                    .collect(),
            })
        })
        .collect()
}

struct ImplementationAnalysisContext<'a> {
    interfaces: &'a BTreeMap<ModuleId, ModuleExports>,
    known: &'a HashSet<String>,
    configured_roots: &'a BTreeSet<String>,
    verify_interfaces: bool,
    work: &'a WorkControl,
}

fn analyze_implementation(
    id: &ModuleId,
    unit: &Unit,
    implementation: &ImplementationUnit,
    context: &ImplementationAnalysisContext<'_>,
) -> (TypeMap, Vec<Diagnostic>, Vec<ContractMismatch>) {
    let module = match &implementation.ast {
        Ok(module) => module,
        Err(diagnostic) => return (TypeMap::default(), vec![diagnostic.clone()], Vec::new()),
    };
    let mut diagnostics = crate::validate::validate_controlled(module, context.work);
    if context.work.poll().is_err() {
        return (TypeMap::default(), Vec::new(), Vec::new());
    }
    if diagnostics.is_empty() {
        diagnostics.extend(resolve_import_visibility(
            module,
            unit.package.as_deref(),
            unit.allowed_roots.as_ref(),
            context.configured_roots,
            context.work,
        ));
        diagnostics.extend(resolve_imports_in_project_controlled(
            module,
            context.known,
            unit.package.as_deref(),
            context.work,
        ));
    }
    let (imports, import_diagnostics) = imports_for(
        module,
        unit.package.as_deref(),
        context.interfaces,
        context.work,
    );
    diagnostics.extend(import_diagnostics);
    diagnostics.extend(validate_static_all_controlled(
        module,
        &imports,
        context.work,
    ));
    if context.work.poll().is_err() {
        return (TypeMap::default(), Vec::new(), Vec::new());
    }
    let mut types = TypeMap::default();
    if diagnostics.is_empty() {
        let (type_diagnostics, type_map, _) =
            check_with_imports_detailed_controlled(module, &imports, id, context.work);
        diagnostics.extend(type_diagnostics);
        types = type_map;
        if diagnostics.is_empty() {
            diagnostics.extend(flow::check_flow_controlled(module, context.work));
            if context.work.poll().is_err() {
                return (TypeMap::default(), Vec::new(), Vec::new());
            }
        }
    }
    let mut mismatches = Vec::new();
    if diagnostics.is_empty() && context.verify_interfaces {
        let implementation_exports =
            collect_exports_in_controlled(module, &imports, id, context.work);
        if let Some(interface) = context.interfaces.get(id) {
            for issue in verify_interface_exports_controlled(
                interface,
                &implementation_exports,
                context.work,
            ) {
                let interface_span = unit
                    .ast
                    .as_ref()
                    .ok()
                    .and_then(|interface| declaration_span(interface, &issue.name, context.work))
                    .unwrap_or(Span {
                        line: 1,
                        col: 1,
                        offset: 0,
                    });
                let implementation_span = declaration_span(module, &issue.name, context.work);
                let kind = if issue.message.contains("is missing interface") {
                    ContractMismatchKind::MissingDeclaration(issue.message.clone())
                } else {
                    ContractMismatchKind::Incompatible(issue.message.clone())
                };
                mismatches.push(ContractMismatch {
                    declaration: interface.declarations.get(&issue.name).cloned(),
                    interface_path: unit.path.clone(),
                    interface_span,
                    implementation_path: Some(implementation.path.clone()),
                    implementation_span,
                    kind,
                });
                let mut diagnostic = Diagnostic::new(
                    DiagnosticCode::Ap2010,
                    issue.message,
                    implementation_span.unwrap_or(interface_span),
                );
                if implementation_span.is_some() {
                    diagnostic.add_related(RelatedLocation::new(
                        &unit.path,
                        "interface contract declared here",
                        interface_span,
                        &unit.source,
                    ));
                    diagnostic.set_rule_id("AP-RULE-INTERFACE-CONTRACT-001");
                    diagnostic.set_remedy(
                        "make the implementation declaration match the interface contract",
                    );
                }
                diagnostics.push(diagnostic);
            }
        }
    }
    let _ = &implementation.source;
    (types, diagnostics, mismatches)
}

fn declaration_span(module: &Module, name: &str, work: &WorkControl) -> Option<Span> {
    module
        .stmts
        .iter()
        .take_while(|_| work.checkpoint(1).is_ok())
        .find_map(|statement| match statement {
            Stmt::TypeAlias {
                name: declared,
                span,
                ..
            }
            | Stmt::FunctionDef {
                name: declared,
                span,
                ..
            }
            | Stmt::ClassDef {
                name: declared,
                span,
                ..
            } if declared == name => Some(*span),
            Stmt::AnnotatedAssign { target, span, .. } | Stmt::Assign { target, span, .. }
                if target == name =>
            {
                Some(*span)
            }
            Stmt::ChainAssign { targets, .. } => targets
                .iter()
                .find_map(|(target, span)| (target == name).then_some(*span)),
            Stmt::UnpackAssign { targets, value, .. } => targets
                .iter()
                .find_map(|(target, span)| (target == name).then_some(*span))
                .or_else(|| {
                    value
                        .named_bindings()
                        .into_iter()
                        .find_map(|(target, span)| (target == name).then_some(span))
                }),
            Stmt::PatternAssign { target, value, .. } => target
                .names()
                .into_iter()
                .find_map(|(target, span)| (target == name).then_some(span))
                .or_else(|| {
                    value
                        .named_bindings()
                        .into_iter()
                        .find_map(|(target, span)| (target == name).then_some(span))
                }),
            other => other
                .direct_exprs()
                .into_iter()
                .flat_map(|expr| expr.named_bindings())
                .find_map(|(target, span)| (target == name).then_some(span)),
        })
}

fn public_module_interfaces(
    interfaces: &BTreeMap<ModuleId, ModuleExports>,
    python_version: PythonVersion,
    work: &WorkControl,
) -> BTreeMap<ModuleId, ModuleInterface> {
    interfaces
        .iter()
        .take_while(|_| work.checkpoint(1).is_ok())
        .map(|(module, interface)| {
            let exports = interface
                .exported_types()
                .into_iter()
                .take_while(|_| work.checkpoint(1).is_ok())
                .map(|(name, ty)| {
                    let symbol = ExportedSymbol {
                        ty,
                        declaration: interface.declarations.get(&name).cloned(),
                        origin: interface
                            .origins
                            .get(&name)
                            .cloned()
                            .unwrap_or_else(|| module.clone()),
                    };
                    (name, symbol)
                })
                .collect();
            (
                module.clone(),
                ModuleInterface {
                    module: module.clone(),
                    python_version,
                    exports,
                },
            )
        })
        .collect()
}

fn select_modules(
    root: &Path,
    candidates: Vec<PathBuf>,
) -> Result<BTreeMap<ModuleId, SelectedModule>, ProjectError> {
    let mut grouped: BTreeMap<ModuleId, Vec<PathBuf>> = BTreeMap::new();
    for path in candidates {
        grouped
            .entry(module_name(root, &path)?)
            .or_default()
            .push(path);
    }
    let mut selected = BTreeMap::new();
    for (id, mut paths) in grouped {
        paths.sort();
        let chosen = match paths.as_slice() {
            [only] => SelectedModule {
                interface: only.clone(),
                implementation: None,
            },
            [a, b] if sibling_stub_pair(a, b) => {
                let (interface, implementation) = if a.extension().is_some_and(|ext| ext == "pyi") {
                    (a.clone(), b.clone())
                } else {
                    (b.clone(), a.clone())
                };
                SelectedModule {
                    interface,
                    implementation: Some(implementation),
                }
            }
            _ => {
                return Err(ProjectError(format!(
                    "duplicate canonical module '{}': {}",
                    id,
                    paths
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )))
            }
        };
        selected.insert(id, chosen);
    }
    Ok(selected)
}

fn sibling_stub_pair(a: &Path, b: &Path) -> bool {
    let extensions = (
        a.extension().and_then(|ext| ext.to_str()),
        b.extension().and_then(|ext| ext.to_str()),
    );
    matches!(
        extensions,
        (Some("py"), Some("pyi")) | (Some("pyi"), Some("py"))
    ) && a.with_extension("") == b.with_extension("")
}

fn build_graph(
    units: &BTreeMap<ModuleId, Unit>,
    known: &HashSet<String>,
    work: &WorkControl,
) -> BTreeMap<ModuleId, BTreeSet<ModuleId>> {
    let mut graph = BTreeMap::new();
    for (id, unit) in units {
        if work.checkpoint(1).is_err() {
            break;
        }
        let mut dependencies = BTreeSet::new();
        // A selected stub's sibling implementation is checked too. Its
        // private imports belong to the same reachable analysis graph.
        let modules = unit.ast.as_ref().ok().into_iter().chain(
            unit.implementation
                .as_ref()
                .and_then(|implementation| implementation.ast.as_ref().ok()),
        );
        for module in modules {
            visit_imports(&module.stmts, work, &mut |import, _| {
                if let Ok(target) = resolve_import_ref(import, unit.package.as_deref()) {
                    if known.contains(&target)
                        && import_root_allowed(&target, unit.allowed_roots.as_ref())
                    {
                        // Importing a submodule also loads its package parents.
                        // Include their declarations, implementations, and
                        // assumptions in the same focused result.
                        let parts: Vec<_> = target.split('.').collect();
                        for end in 1..=parts.len() {
                            let prefix = parts[..end].join(".");
                            if known.contains(&prefix) {
                                dependencies.insert(ModuleId::new(prefix));
                            }
                        }
                    }
                }
            });
        }
        graph.insert(id.clone(), dependencies);
    }
    graph
}

fn import_root_allowed(target: &str, allowed_roots: Option<&BTreeSet<String>>) -> bool {
    let Some(allowed_roots) = allowed_roots else {
        return true;
    };
    let root = target.split('.').next().unwrap_or_default();
    allowed_roots.contains(root)
}

fn resolve_import_visibility(
    module: &Module,
    package: Option<&str>,
    allowed_roots: Option<&BTreeSet<String>>,
    configured_roots: &BTreeSet<String>,
    work: &WorkControl,
) -> Vec<Diagnostic> {
    let Some(allowed_roots) = allowed_roots else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    visit_imports(&module.stmts, work, &mut |import, span| {
        let Ok(target) = resolve_import_ref(import, package) else {
            return;
        };
        let root = target.split('.').next().unwrap_or_default();
        if configured_roots.contains(root) && !allowed_roots.contains(root) {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::Ap3002,
                format!("import of undeclared project dependency '{root}'"),
                span,
            ));
        }
    });
    diagnostics
}

fn visit_imports(stmts: &[Stmt], work: &WorkControl, visit: &mut impl FnMut(&ImportRef, Span)) {
    for stmt in stmts {
        if work.checkpoint(1).is_err() {
            return;
        }
        match stmt {
            Stmt::Import { names, span } => {
                for (module, _) in names {
                    visit(
                        &ImportRef {
                            level: 0,
                            module: Some(module.clone()),
                        },
                        *span,
                    );
                }
            }
            Stmt::FromImport { import, span, .. } => visit(import, *span),
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                visit_imports(then_body, work, visit);
                for (_, body) in elifs {
                    visit_imports(body, work, visit);
                }
                if let Some(body) = else_body {
                    visit_imports(body, work, visit);
                }
            }
            Stmt::While {
                body, else_body, ..
            }
            | Stmt::For {
                body, else_body, ..
            } => {
                visit_imports(body, work, visit);
                if let Some(else_body) = else_body {
                    visit_imports(else_body, work, visit);
                }
            }
            Stmt::With { body, .. } => visit_imports(body, work, visit),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                visit_imports(body, work, visit);
                for handler in handlers {
                    visit_imports(&handler.body, work, visit);
                }
                for suite in [else_body, finally_body].into_iter().flatten() {
                    visit_imports(suite, work, visit);
                }
            }
            Stmt::FunctionDef { body, .. } | Stmt::ClassDef { body, .. } => {
                visit_imports(body, work, visit)
            }
            _ => {}
        }
    }
}

fn reachable_modules(
    entry: &ModuleId,
    graph: &BTreeMap<ModuleId, BTreeSet<ModuleId>>,
    work: &WorkControl,
) -> BTreeSet<ModuleId> {
    let mut reachable = BTreeSet::new();
    let mut pending = vec![entry.clone()];
    while let Some(id) = pending.pop() {
        if work.checkpoint(1).is_err() {
            break;
        }
        if !reachable.insert(id.clone()) {
            continue;
        }
        if let Some(dependencies) = graph.get(&id) {
            pending.extend(dependencies.iter().cloned());
        }
    }
    reachable
}

fn stabilize_interfaces(
    units: &BTreeMap<ModuleId, Unit>,
    graph: &BTreeMap<ModuleId, BTreeSet<ModuleId>>,
    work: &WorkControl,
) -> Result<BTreeMap<ModuleId, ModuleExports>, ProjectError> {
    let components = strongly_connected_components(graph, work);
    control_project(work.poll())?;
    let mut interfaces = BTreeMap::new();
    let mut pending: Vec<BTreeSet<ModuleId>> = components
        .into_iter()
        .map(|component| component.into_iter().collect())
        .collect();
    while !pending.is_empty() {
        control_project(work.checkpoint(1))?;
        let Some(index) = pending.iter().position(|component| {
            component.iter().all(|id| {
                graph[id].iter().all(|dependency| {
                    component.contains(dependency) || interfaces.contains_key(dependency)
                })
            })
        }) else {
            return Err(ProjectError(
                "module dependency graph could not be ordered".into(),
            ));
        };
        let component = pending.remove(index);
        let cyclic = component.len() > 1 || component.iter().any(|id| graph[id].contains(id));
        if !cyclic {
            let id = component.iter().next().expect("non-empty SCC");
            if let Some(Unit {
                ast: Ok(module),
                package,
                ..
            }) = units.get(id)
            {
                let (imports, _) = imports_for(module, package.as_deref(), &interfaces, work);
                interfaces.insert(
                    id.clone(),
                    collect_exports_in_controlled(module, &imports, id, work),
                );
                control_project(work.poll())?;
            }
            continue;
        }

        for id in &component {
            interfaces.entry(id.clone()).or_default();
        }
        let declaration_bound = component
            .iter()
            .filter_map(|id| units.get(id))
            .filter_map(|unit| unit.ast.as_ref().ok())
            .map(|module| module.stmts.len())
            .sum::<usize>()
            + component.len()
            + 1;
        let mut seen = Vec::<Vec<(ModuleId, ModuleExports)>>::new();
        let mut stable = false;
        for _ in 0..=declaration_bound {
            control_project(work.checkpoint(1))?;
            let before: Vec<_> = component
                .iter()
                .map(|id| (id.clone(), interfaces[id].clone()))
                .collect();
            let mut next = before.clone();
            for (id, exports) in &mut next {
                control_project(work.checkpoint(1))?;
                if let Some(Unit {
                    ast: Ok(module),
                    package,
                    ..
                }) = units.get(id)
                {
                    let (imports, _) = imports_for(module, package.as_deref(), &interfaces, work);
                    *exports = collect_exports_in_controlled(module, &imports, id, work);
                    control_project(work.poll())?;
                }
            }
            if next == before {
                stable = true;
                break;
            }
            if seen.contains(&next) {
                return Err(ProjectError(format!(
                    "interface stabilization oscillated in component {}",
                    component
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            seen.push(before);
            for (id, exports) in next {
                interfaces.insert(id, exports);
            }
        }
        if !stable {
            return Err(ProjectError(format!(
                "interface stabilization exceeded its finite bound in component {}",
                component
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
    }
    Ok(interfaces)
}

fn imports_for(
    module: &Module,
    package: Option<&str>,
    interfaces: &BTreeMap<ModuleId, ModuleExports>,
    work: &WorkControl,
) -> (ModuleExports, Vec<Diagnostic>) {
    let mut imports = ModuleExports::default();
    let mut diagnostics = Vec::new();
    for (module_id, interface) in interfaces {
        if work.checkpoint(1).is_err() {
            return (imports, diagnostics);
        }
        imports.alias_bodies.extend(interface.alias_bodies.clone());
        imports
            .alias_parameters
            .extend(interface.alias_parameters.clone());
        imports
            .module_members
            .insert(module_id.clone(), interface.exported_types());
        for (name, class) in &interface.classes {
            if work.checkpoint(1).is_err() {
                return (imports, diagnostics);
            }
            let canonical = interface
                .class_ids
                .get(name)
                .cloned()
                .unwrap_or_else(|| class.name.clone());
            imports.classes.insert(canonical.clone(), class.clone());
            imports.class_names.insert(canonical.clone());
            imports.class_ids.insert(canonical.clone(), canonical);
        }
    }
    for statement in &module.stmts {
        if work.checkpoint(1).is_err() {
            return (imports, diagnostics);
        }
        if let Stmt::Import { names, .. } = statement {
            for (target, alias) in names {
                let parts: Vec<&str> = target.split('.').collect();
                for index in 1..parts.len() {
                    let parent = ModuleId::new(parts[..index].join("."));
                    let child = ModuleId::new(parts[..=index].join("."));
                    if interfaces.contains_key(&parent) && interfaces.contains_key(&child) {
                        imports
                            .module_members
                            .entry(parent)
                            .or_default()
                            .insert(parts[index].to_string(), Type::Module(child));
                    }
                }
                let bound_module = if alias.is_some() {
                    ModuleId::new(target.clone())
                } else {
                    ModuleId::new(parts.first().copied().unwrap_or(target).to_string())
                };
                let local = alias
                    .clone()
                    .unwrap_or_else(|| parts.first().copied().unwrap_or(target).to_string());
                imports
                    .values
                    .insert(local.clone(), Type::Module(bound_module.clone()));
                imports.origins.insert(local, bound_module);
                if let Some(source) = interfaces.get(&ModuleId::new(target.clone())) {
                    let prefix = alias.as_deref().unwrap_or(target);
                    for (exported, class) in &source.classes {
                        let qualified = format!("{prefix}.{exported}");
                        let canonical = source
                            .class_ids
                            .get(exported)
                            .cloned()
                            .unwrap_or_else(|| class.name.clone());
                        imports.classes.insert(qualified.clone(), class.clone());
                        imports.class_names.insert(qualified.clone());
                        imports.class_ids.insert(qualified.clone(), canonical);
                        if let Some(rules) = source.generic_rules.get(exported) {
                            imports.generic_rules.insert(qualified, rules.clone());
                        }
                    }
                    for (exported, ty) in &source.aliases {
                        let qualified = format!("{prefix}.{exported}");
                        imports.aliases.insert(qualified.clone(), ty.clone());
                        if let Some(params) = source.alias_params.get(exported) {
                            imports
                                .alias_params
                                .insert(qualified.clone(), params.clone());
                        }
                        if let Some(id) = source.alias_ids.get(exported) {
                            imports.alias_ids.insert(qualified, id.clone());
                        }
                    }
                }
            }
            continue;
        }
        let Stmt::FromImport {
            import,
            names,
            span,
        } = statement
        else {
            continue;
        };
        let Ok(resolved) = resolve_import_ref(import, package) else {
            continue;
        };
        if resolved == "typing" || resolved == "dataclasses" || resolved == "enum" {
            continue;
        }
        let Some(source) = interfaces.get(&ModuleId::new(resolved.clone())) else {
            continue;
        };
        for (exported, alias) in names {
            if work.checkpoint(1).is_err() {
                return (imports, diagnostics);
            }
            let local = alias.as_deref().unwrap_or(exported);
            let mut found = false;
            if let Some(value) = source.values.get(exported) {
                imports.values.insert(local.to_string(), value.clone());
                found = true;
            }
            if let Some(function) = source.functions.get(exported) {
                imports
                    .functions
                    .insert(local.to_string(), function.clone());
                if source.verified_predicates.contains(exported) {
                    imports.verified_predicates.insert(local.to_string());
                }
                found = true;
            }
            if let Some(class) = source.classes.get(exported) {
                let canonical = source
                    .class_ids
                    .get(exported)
                    .cloned()
                    .unwrap_or_else(|| class.name.clone());
                imports.classes.insert(local.to_string(), class.clone());
                imports.classes.insert(canonical.clone(), class.clone());
                imports.class_names.insert(local.to_string());
                imports.class_ids.insert(local.to_string(), canonical);
                found = true;
            }
            if let Some(ty) = source.aliases.get(exported) {
                imports.aliases.insert(local.to_string(), ty.clone());
                if let Some(params) = source.alias_params.get(exported) {
                    imports
                        .alias_params
                        .insert(local.to_string(), params.clone());
                }
                if let Some(alias_id) = source.alias_ids.get(exported) {
                    imports
                        .alias_ids
                        .insert(local.to_string(), alias_id.clone());
                }
                found = true;
            }
            if let Some(rules) = source.generic_rules.get(exported) {
                imports
                    .generic_rules
                    .insert(local.to_string(), rules.clone());
            }
            if !found {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::Ap3001,
                    format!("module '{resolved}' does not export '{exported}'"),
                    *span,
                ));
            } else {
                imports.origins.insert(
                    local.to_string(),
                    source
                        .origins
                        .get(exported)
                        .cloned()
                        .unwrap_or_else(|| ModuleId::new(resolved.clone())),
                );
                if let Some(declaration) = source.declarations.get(exported) {
                    imports
                        .declarations
                        .insert(local.to_string(), declaration.clone());
                }
            }
        }
    }
    (imports, diagnostics)
}

pub(crate) fn resolve_import_ref(import: &ImportRef, package: Option<&str>) -> Result<String, ()> {
    if import.level == 0 {
        return import.module.clone().ok_or(());
    }
    let Some(package) = package else {
        return Err(());
    };
    let mut parts: Vec<&str> = package.split('.').filter(|part| !part.is_empty()).collect();
    let ascents = usize::from(import.level - 1);
    if ascents >= parts.len() {
        return Err(());
    }
    parts.truncate(parts.len() - ascents);
    let mut resolved = parts.join(".");
    if let Some(suffix) = &import.module {
        resolved.push('.');
        resolved.push_str(suffix);
    }
    Ok(resolved)
}

fn strongly_connected_components(
    graph: &BTreeMap<ModuleId, BTreeSet<ModuleId>>,
    work: &WorkControl,
) -> Vec<Vec<ModuleId>> {
    fn finish(
        id: &ModuleId,
        graph: &BTreeMap<ModuleId, BTreeSet<ModuleId>>,
        seen: &mut BTreeSet<ModuleId>,
        order: &mut Vec<ModuleId>,
        work: &WorkControl,
    ) {
        if work.checkpoint(1).is_err() {
            return;
        }
        if !seen.insert(id.clone()) {
            return;
        }
        for dependency in &graph[id] {
            finish(dependency, graph, seen, order, work);
        }
        order.push(id.clone());
    }
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for id in graph.keys() {
        finish(id, graph, &mut seen, &mut order, work);
    }
    let mut reverse: BTreeMap<ModuleId, BTreeSet<ModuleId>> = graph
        .keys()
        .cloned()
        .map(|id| (id, BTreeSet::new()))
        .collect();
    for (id, dependencies) in graph {
        for dependency in dependencies {
            reverse
                .entry(dependency.clone())
                .or_default()
                .insert(id.clone());
        }
    }
    fn collect(
        id: &ModuleId,
        graph: &BTreeMap<ModuleId, BTreeSet<ModuleId>>,
        seen: &mut BTreeSet<ModuleId>,
        component: &mut Vec<ModuleId>,
        work: &WorkControl,
    ) {
        if work.checkpoint(1).is_err() {
            return;
        }
        if !seen.insert(id.clone()) {
            return;
        }
        component.push(id.clone());
        for next in &graph[id] {
            collect(next, graph, seen, component, work);
        }
    }
    seen.clear();
    let mut out = Vec::new();
    while let Some(id) = order.pop() {
        if work.checkpoint(1).is_err() {
            break;
        }
        if seen.contains(&id) {
            continue;
        }
        let mut component = Vec::new();
        collect(&id, &reverse, &mut seen, &mut component, work);
        component.sort();
        out.push(component);
    }
    out
}

fn discover_root(
    root: &Path,
    out: &mut Vec<PathBuf>,
    control: &mut AnalysisControl<'_>,
) -> Result<(), ProjectError> {
    discover_dir(root, out, control)
}

fn discover_dir(
    dir: &Path,
    out: &mut Vec<PathBuf>,
    control: &mut AnalysisControl<'_>,
) -> Result<(), ProjectError> {
    control_project(control.checkpoint(1))?;
    let mut entries = fs::read_dir(dir)
        .map_err(|error| ProjectError(format!("cannot read {}: {error}", dir.display())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| ProjectError(error.to_string()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        control_project(control.checkpoint(1))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| ProjectError(format!("cannot stat {}: {error}", path.display())))?;
        if file_type.is_dir() {
            if has_initializer(&path) {
                discover_dir(&path, out, control)?;
            }
        } else if file_type.is_file() && is_python_source(&path) {
            control_project(control.register_project_file())?;
            out.push(path);
        }
    }
    Ok(())
}

fn has_initializer(dir: &Path) -> bool {
    dir.join("__init__.py").is_file() || dir.join("__init__.pyi").is_file()
}

fn inferred_file_root(path: &Path) -> PathBuf {
    let mut root = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    while has_initializer(&root) {
        let Some(parent) = root.parent() else {
            break;
        };
        root = parent.to_path_buf();
    }
    root
}

fn is_python_source(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "py" || extension == "pyi")
}

fn module_name(root: &Path, path: &Path) -> Result<ModuleId, ProjectError> {
    let relative = path.strip_prefix(root).map_err(|error| {
        ProjectError(format!(
            "{} is outside source root: {error}",
            path.display()
        ))
    })?;
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let mut parts = Vec::new();
    let mut cursor = root.to_path_buf();
    for component in parent.components() {
        let part = component.as_os_str().to_string_lossy().into_owned();
        cursor.push(&part);
        if !has_initializer(&cursor) {
            return Err(ProjectError(format!(
                "missing package initializer in {}",
                cursor.display()
            )));
        }
        parts.push(part);
    }
    let stem = relative
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| ProjectError(format!("invalid module filename {}", path.display())))?;
    if stem != "__init__" || parts.is_empty() {
        parts.push(stem.to_string());
    }
    Ok(ModuleId::new(parts.join(".")))
}

fn package_context(id: &ModuleId, path: &Path) -> Option<String> {
    let is_initializer = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem == "__init__");
    if is_initializer {
        return (id.as_str() != "__init__").then(|| id.as_str().to_string());
    }
    id.as_str()
        .rsplit_once('.')
        .map(|(package, _)| package.to_string())
}

#[cfg(test)]
mod control_tests {
    use super::*;
    use crate::control::{
        AnalysisControl, AnalysisLimits, CancellationToken, ControlError, LimitKind,
    };

    #[test]
    fn project_graph_walk_uses_the_shared_work_control() {
        let graph = BTreeMap::from([(ModuleId::new("pkg"), BTreeSet::new())]);
        let limits = AnalysisLimits {
            max_work_units: 0,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();

        assert!(strongly_connected_components(&graph, &work).is_empty());
        assert!(matches!(
            work.poll(),
            Err(ControlError::Limited(limit))
                if limit.kind == LimitKind::WorkUnits
                    && limit.limit == 0
                    && limit.observed == 1
        ));
    }
}
