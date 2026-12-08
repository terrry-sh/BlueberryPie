//! ApplePie static type checker (M8) — a strict checker for a restricted
//! Python 3.15 subset (STATIC_ANALYSER.md).
//!
//! The checker parses source with its own AST ([`crate::ast`]) and parser,
//! validates subset conformance (`AP1xxx`), resolves imports (`AP3xxx`), and
//! type-checks (`AP2xxx`). The runtime pipeline is untouched.

#![forbid(unsafe_code)]

pub mod ast;
pub mod control;
pub mod diagnostics;
pub mod execution;
pub mod flow;
pub mod identity;
pub mod monomorph;
pub mod options;
pub mod parser;
pub mod project;
pub mod resolve;
pub mod typecheck;
pub mod validate;

pub use ast::{CallArg, ParamKind};
pub use control::{
    AnalysisFailure, AnalysisLimits, AnalysisOutcome, CancellationToken, LimitExceeded, LimitKind,
};
pub use diagnostics::{Diagnostic, DiagnosticCode, RelatedLocation, TextRange};
pub use identity::{DeclId, ModuleId};
pub use monomorph::monomorphize;
pub use options::{AnalysisOptions, InterfacePolicy, PythonVersion};
pub use parser::parse_checked;
pub use project::{
    analyze_configured_project, analyze_configured_project_controlled,
    analyze_configured_project_with_sources, analyze_configured_project_with_sources_and_options,
    analyze_configured_snapshot, analyze_project, analyze_project_controlled, analyze_project_with,
    capture_configured_project, discover_project_manifest, load_project_config, Acceptance,
    AssumptionReason, ConfiguredProjectSnapshot, ContractMismatch, ContractMismatchKind,
    DependencyAssumption, DependencyConfig, ExportedSymbol, FileAnalysis, InterfacePair,
    MemberConformance, ModuleInterface, ProjectAnalysis, ProjectConfig, ProjectDiagnostic,
    ProjectError, ProjectOptions, ProtocolConformance, ProtocolSourceId,
};
pub use typecheck::{
    check, validate_recursive_aliases, AliasApplication, AliasGraph, AliasProductivityError,
    BindingType, CallArgumentShape, CallableParam, CallableSignature, ExpansionFailure,
    FunctionSpecialization, InvalidationCause, MonomorphizationError, MonomorphizedTypes,
    NarrowingSnapshot, ParameterShape, Place, Type, TypeMap, TypeParamRule, Variance,
};

/// The result of a full analysis: every diagnostic plus the type inferred for
/// every expression (for LSP hover).
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub diagnostics: Vec<Diagnostic>,
    pub types: TypeMap,
    pub python_version: PythonVersion,
}

/// A source analysis together with the exact syntax tree it checked. The
/// module is absent only when lexing or parsing failed, or analysis stopped.
#[derive(Debug, Clone)]
pub struct CheckedSourceAnalysis {
    pub analysis: Analysis,
    pub module: Option<ast::Module>,
}

impl Analysis {
    /// Concrete bindings and function instances for a successful source
    /// analysis. Callers should check diagnostics before using this table.
    pub fn monomorphized_types(&self) -> Result<MonomorphizedTypes, MonomorphizationError> {
        monomorphize(&[&self.types])
    }

    /// Deterministic heap-capacity accounting for retaining this result in a
    /// host cache. The inline [`Analysis`] value itself is excluded.
    pub fn retained_heap_bytes(&self) -> usize {
        self.diagnostics
            .capacity()
            .saturating_mul(std::mem::size_of::<Diagnostic>())
            .saturating_add(self.diagnostics.iter().fold(0usize, |total, diagnostic| {
                total.saturating_add(diagnostic.retained_heap_bytes())
            }))
            .saturating_add(self.types.retained_heap_bytes())
    }

    pub fn callable_signature(&self, offset: u32) -> Option<CallableSignature> {
        self.types.callable_signature_at(offset)
    }

    pub fn narrowing_at(&self, offset: u32) -> impl Iterator<Item = &NarrowingSnapshot> {
        self.types.narrowings_at(offset)
    }
}

/// Run the full checker pipeline over `source`: parse, subset-validate,
/// resolve imports, type-check, and flow-analyze. Returns every diagnostic in
/// order.
pub fn check_source(source: &str) -> Vec<Diagnostic> {
    analyze(source).diagnostics
}

pub fn check_source_with_options(source: &str, options: &AnalysisOptions) -> Vec<Diagnostic> {
    analyze_with_options(source, options).diagnostics
}

/// Like [`check_source`], but also records the type inferred for every
/// expression, keyed by byte offset. The type map is populated whenever the
/// type-check pass runs (i.e. on clean validation/resolution), even when
/// type errors are reported.
pub fn analyze(source: &str) -> Analysis {
    analyze_with_options(source, &AnalysisOptions::default())
}

/// Analyze one source snapshot and retain its checked AST for compilation.
/// This shares the normal checker pipeline and resource limits.
pub fn analyze_for_execution(source: &str) -> CheckedSourceAnalysis {
    let options = AnalysisOptions::default();
    let limits = AnalysisLimits::default();
    let cancellation = CancellationToken::new();
    match analyze_controlled_with_module(source, &options, &limits, &cancellation) {
        AnalysisOutcome::Complete(result) => result,
        AnalysisOutcome::Cancelled => CheckedSourceAnalysis {
            analysis: interrupted_analysis(
                options.python_version,
                "analysis was cancelled before completion",
            ),
            module: None,
        },
        AnalysisOutcome::Limited(limit) => CheckedSourceAnalysis {
            analysis: interrupted_analysis(
                options.python_version,
                format!("analysis resource limit exceeded: {limit}"),
            ),
            module: None,
        },
        AnalysisOutcome::Failed(failure) => CheckedSourceAnalysis {
            analysis: interrupted_analysis(
                options.python_version,
                format!("analysis failed before completion: {failure}"),
            ),
            module: None,
        },
    }
}

pub fn analyze_with_options(source: &str, options: &AnalysisOptions) -> Analysis {
    let limits = AnalysisLimits::default();
    let cancellation = CancellationToken::new();
    match analyze_controlled(source, options, &limits, &cancellation) {
        AnalysisOutcome::Complete(analysis) => analysis,
        AnalysisOutcome::Cancelled => interrupted_analysis(
            options.python_version,
            "analysis was cancelled before completion",
        ),
        AnalysisOutcome::Limited(limit) => interrupted_analysis(
            options.python_version,
            format!("analysis resource limit exceeded: {limit}"),
        ),
        AnalysisOutcome::Failed(failure) => interrupted_analysis(
            options.python_version,
            format!("analysis failed before completion: {failure}"),
        ),
    }
}

/// Run the source checker with explicit deterministic limits and cooperative
/// cancellation. Interrupted runs never contain a partial [`Analysis`].
pub fn analyze_controlled(
    source: &str,
    options: &AnalysisOptions,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> AnalysisOutcome<Analysis> {
    match analyze_controlled_with_module(source, options, limits, cancellation) {
        AnalysisOutcome::Complete(result) => AnalysisOutcome::Complete(result.analysis),
        AnalysisOutcome::Cancelled => AnalysisOutcome::Cancelled,
        AnalysisOutcome::Limited(limit) => AnalysisOutcome::Limited(limit),
        AnalysisOutcome::Failed(failure) => AnalysisOutcome::Failed(failure),
    }
}

fn analyze_controlled_with_module(
    source: &str,
    options: &AnalysisOptions,
    limits: &AnalysisLimits,
    cancellation: &CancellationToken,
) -> AnalysisOutcome<CheckedSourceAnalysis> {
    let mut control = match control::AnalysisControl::new(limits, cancellation) {
        Ok(control) => control,
        Err(failure) => return AnalysisOutcome::Failed(failure),
    };
    if let Err(error) = control.check_source_bytes(source.len()) {
        return error.into();
    }
    if let Err(error) = control.checkpoint(1) {
        return error.into();
    }
    let tokens = match applepie_lexer::lex(source) {
        Ok(tokens) => tokens,
        Err(error) => {
            let mut diagnostics = vec![Diagnostic::new(
                DiagnosticCode::Ap0001,
                error.kind.to_string(),
                error.span,
            )];
            diagnostics::attach_source_ranges(source, &mut diagnostics);
            return complete_checked(
                CheckedSourceAnalysis {
                    analysis: Analysis {
                        diagnostics,
                        types: TypeMap::default(),
                        python_version: options.python_version,
                    },
                    module: None,
                },
                &mut control,
            );
        }
    };
    if let Err(error) = control.checkpoint(tokens.len() as u64) {
        return error.into();
    }
    let module = match parser::parse_checked_tokens(tokens) {
        Ok(m) => m,
        Err(err) => {
            let mut diagnostics = vec![err.into_diagnostic()];
            diagnostics::attach_source_ranges(source, &mut diagnostics);
            return complete_checked(
                CheckedSourceAnalysis {
                    analysis: Analysis {
                        diagnostics,
                        types: TypeMap::default(),
                        python_version: options.python_version,
                    },
                    module: None,
                },
                &mut control,
            );
        }
    };
    if let Err(error) = control.checkpoint(1) {
        return error.into();
    }
    let mut diags = Vec::new();
    diags.extend(validate::validate_controlled(
        &module,
        &control.work_control(),
    ));
    if let Err(error) = control.poll() {
        return error.into();
    }
    if let Err(error) = control.check_diagnostics(diags.len()) {
        return error.into();
    }
    let mut types = TypeMap::default();
    if diags.is_empty() {
        if let Err(error) = control.checkpoint(1) {
            return error.into();
        }
        diags.extend(resolve::resolve_imports_controlled(
            &module,
            &control.work_control(),
        ));
        if let Err(error) = control.poll() {
            return error.into();
        }
        if let Err(error) = control.check_diagnostics(diags.len()) {
            return error.into();
        }
        if diags.is_empty() {
            if let Err(error) = control.checkpoint(1) {
                return error.into();
            }
            diags.extend(typecheck::validate_static_all_controlled(
                &module,
                &typecheck::ModuleExports::default(),
                &control.work_control(),
            ));
            if let Err(error) = control.poll() {
                return error.into();
            }
            if let Err(error) = control.check_diagnostics(diags.len()) {
                return error.into();
            }
        }
        if diags.is_empty() {
            if let Err(error) = control.checkpoint(1) {
                return error.into();
            }
            let work = control.work_control();
            let (checker_diags, checker_types) =
                typecheck::check_with_types_controlled(&module, &work);
            if let Err(error) = control.poll() {
                return error.into();
            }
            diags.extend(checker_diags);
            types = checker_types;
            if let Err(error) = control.check_diagnostics(diags.len()) {
                return error.into();
            }
            if diags.is_empty() {
                if let Err(error) = control.checkpoint(1) {
                    return error.into();
                }
                diags.extend(flow::check_flow_controlled(&module, &work));
                if let Err(error) = control.poll() {
                    return error.into();
                }
                if let Err(error) = control.check_diagnostics(diags.len()) {
                    return error.into();
                }
            }
        }
    }
    if diags.is_empty() {
        if let Err(error) = monomorphize(&[&types]) {
            return AnalysisOutcome::Failed(AnalysisFailure::new(format!(
                "could not assign concrete types after monomorphization: {error:?}"
            )));
        }
    }
    diagnostics::attach_source_ranges(source, &mut diags);
    types.attach_source_ranges(source);
    complete_checked(
        CheckedSourceAnalysis {
            analysis: Analysis {
                diagnostics: diags,
                types,
                python_version: options.python_version,
            },
            module: Some(module),
        },
        &mut control,
    )
}

fn complete_checked(
    result: CheckedSourceAnalysis,
    control: &mut control::AnalysisControl<'_>,
) -> AnalysisOutcome<CheckedSourceAnalysis> {
    match control
        .poll()
        .and_then(|()| control.check_diagnostics(result.analysis.diagnostics.len()))
    {
        Ok(()) => AnalysisOutcome::Complete(result),
        Err(error) => error.into(),
    }
}

fn interrupted_analysis(python_version: PythonVersion, message: impl Into<String>) -> Analysis {
    Analysis {
        diagnostics: vec![Diagnostic::new(
            DiagnosticCode::Ap0001,
            message,
            applepie_token::Span::new(1, 1, 0),
        )],
        types: TypeMap::default(),
        python_version,
    }
}
