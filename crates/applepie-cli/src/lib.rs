//! CLI library (P6, M2): the full lex → parse → for-lowering → analyse →
//! compile → run pipeline behind a single error report, plus a disassembly
//! helper. Analysis is a hard gate: a program with any diagnostic is rejected
//! before code generation. The thin `main.rs` binary and the golden-script
//! test harness both consume this.
//!
//! M8 adds `check`: run the static type checker (applepie-checker) over a
//! file, returning every `APxxxx` diagnostic (STATIC_ANALYSER.md).

#![forbid(unsafe_code)]

pub mod capabilities;
mod session;

pub use applepie_compiler::checked::Unsupported as UnsupportedCapability;
pub use session::CheckedSession;

use std::collections::HashSet;
use std::path::PathBuf;

use applepie_analyser::{analyse_with_bindings, Diagnostic};
use applepie_bytecode::{disassemble, Program};
use applepie_checker::execution::ExecutionInputError;
use applepie_compiler::checked::CheckedCompileError;
use applepie_compiler::{compile, CompileError};
use applepie_lexer::{lex, LexError};
use applepie_parser::{lower_for_loops, parse, ParseError};
use applepie_token::Span;
use applepie_vm::{ExecutionLimits, Vm, VmError};

/// A failure from any pipeline stage, with its source span.
#[derive(Debug, Clone, PartialEq)]
pub enum CliError {
    Lex(LexError),
    Parse(ParseError),
    /// Strict Python 3.15 subset diagnostics, before runtime compilation.
    Check(Vec<applepie_checker::Diagnostic>),
    /// Checker-admitted syntax that the bytecode backend cannot yet execute.
    Unsupported(UnsupportedCapability),
    /// One or more static-analysis diagnostics; compilation is skipped.
    Analyse(Vec<Diagnostic>),
    Compile(CompileError),
    Vm(VmError),
}

impl CliError {
    /// The source location the error points at (the first diagnostic for an
    /// analysis failure).
    pub fn span(&self) -> Span {
        match self {
            CliError::Lex(e) => e.span,
            CliError::Parse(e) => e.span,
            CliError::Check(diags) => {
                diags
                    .first()
                    .expect("checker failure carries at least one diagnostic")
                    .span
            }
            CliError::Unsupported(error) => error.span,
            CliError::Analyse(diags) => {
                diags
                    .first()
                    .expect("analysis failure carries at least one diagnostic")
                    .span
            }
            CliError::Compile(e) => match e {
                CompileError::ExpressionTooDeep { span }
                | CompileError::TooManyBindings { span }
                | CompileError::InvalidCheckedInput { span }
                | CompileError::BytecodeLimit { span } => *span,
            },
            CliError::Vm(e) => e.span,
        }
    }

    /// The human-readable message without position (the first diagnostic's
    /// message for an analysis failure; `error[Exxxx]: ...`).
    pub fn message(&self) -> String {
        match self {
            CliError::Lex(e) => e.kind.to_string(),
            CliError::Parse(e) => e.kind.to_string(),
            CliError::Check(diags) => diags
                .first()
                .expect("checker failure carries at least one diagnostic")
                .message
                .clone(),
            CliError::Unsupported(error) => {
                format!("unsupported interpreter capability: {}", error.feature)
            }
            CliError::Analyse(diags) => diags
                .first()
                .expect("analysis failure carries at least one diagnostic")
                .message
                .clone(),
            CliError::Compile(e) => e.to_string(),
            CliError::Vm(e) => e.to_string(),
        }
    }

    /// Render as `file:line:col: message`. Analysis failures render every
    /// diagnostic, one per line.
    pub fn render(&self, file: &str) -> String {
        match self {
            CliError::Check(diags) => diags
                .iter()
                .map(|d| d.render(file))
                .collect::<Vec<_>>()
                .join("\n"),
            CliError::Analyse(diags) => diags
                .iter()
                .map(|d| d.render(file))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => {
                let s = self.span();
                format!("{file}:{}:{}: {}", s.line, s.col, self.message())
            }
        }
    }
}

/// Compile a source string into a [`Program`], gated on the analyser. Any
/// diagnostic rejects the program before code generation.
pub fn compile_source(source: &str) -> Result<Program, CliError> {
    compile_source_in(source, &HashSet::new())
}

/// As [`compile_source`], but with module-level bindings that already exist
/// before the module runs. The REPL passes the persistent VM's current
/// globals so a command can reference names bound by earlier commands.
pub fn compile_source_in(source: &str, predeclared: &HashSet<String>) -> Result<Program, CliError> {
    let tokens = lex(source).map_err(CliError::Lex)?;
    let module = parse(tokens).map_err(CliError::Parse)?;
    let module = lower_for_loops(module);
    let analysis = analyse_with_bindings(&module, predeclared);
    if !analysis.diagnostics.is_empty() {
        return Err(CliError::Analyse(analysis.diagnostics));
    }
    compile(&module, &analysis.symbols).map_err(CliError::Compile)
}

/// Run a compiled program, returning everything `print` emitted.
pub fn run_program(program: &Program) -> Result<String, CliError> {
    let mut vm = Vm::new();
    vm.run_module(program).map_err(CliError::Vm)?;
    Ok(vm.output().to_string())
}

/// Compile and run a source string, returning the captured output.
pub fn run_source(source: &str) -> Result<String, CliError> {
    run_program(&compile_source(source)?)
}

/// Compile a source file after strict checker admission. The checked AST is
/// compiled with its immutable binding plan and type inventory; neither the
/// legacy parser nor the legacy analyser is used for this path.
pub fn compile_checked_source(source: &str) -> Result<Program, CliError> {
    compile_checked_source_staged(source).map_err(|(_, error)| error)
}

/// The production checked compiler with the first failed preparation stage.
/// Functional workers use this to report admission without repeating analysis.
pub fn compile_checked_source_staged(source: &str) -> Result<Program, (&'static str, CliError)> {
    let checked = applepie_checker::analyze_for_execution(source);
    if !checked.analysis.diagnostics.is_empty() {
        return Err(("analysis", CliError::Check(checked.analysis.diagnostics)));
    }
    let input = checked
        .execution_input()
        .map_err(|error| ("execution_input", input_error(error)))?;
    applepie_compiler::checked::compile(&input).map_err(checked_compile_error)
}

fn input_error(error: ExecutionInputError) -> CliError {
    CliError::Compile(match error {
        ExecutionInputError::TooManyBindings { span } => CompileError::TooManyBindings { span },
        _ => CompileError::InvalidCheckedInput {
            span: Span::new(1, 1, 0),
        },
    })
}

fn checked_compile_error(error: CheckedCompileError) -> (&'static str, CliError) {
    match error {
        CheckedCompileError::Unsupported(error) => ("capability", CliError::Unsupported(error)),
        CheckedCompileError::Compile(error) => ("compile", CliError::Compile(error)),
    }
}

/// Execute a checked source file. Unsupported runtime features fail during
/// compilation, before any user statement can run.
pub fn run_checked_source(source: &str) -> Result<String, CliError> {
    let outcome = run_checked_source_outcome(source);
    match outcome.error {
        Some(error) => Err(error),
        None => Ok(outcome.stdout),
    }
}

/// The checked execution result retains output produced before a VM error.
/// Admission and compilation failures always have empty stdout.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedRunOutcome {
    pub stdout: String,
    pub error: Option<CliError>,
}

pub fn run_checked_source_outcome(source: &str) -> CheckedRunOutcome {
    run_checked_source_with_limits(source, None)
}

/// Run checked source with optional host limits for instructions and output.
pub fn run_checked_source_with_limits(
    source: &str,
    limits: Option<ExecutionLimits>,
) -> CheckedRunOutcome {
    let program = match compile_checked_source(source) {
        Ok(program) => program,
        Err(error) => {
            return CheckedRunOutcome {
                stdout: String::new(),
                error: Some(error),
            }
        }
    };
    let mut vm = limits.map_or_else(Vm::new, Vm::with_execution_limits);
    let error = vm.run_module(&program).err().map(CliError::Vm);
    CheckedRunOutcome {
        stdout: vm.output().to_string(),
        error,
    }
}

#[derive(Debug)]
pub struct ProjectRunOutcome {
    pub stdout: String,
    pub error: Option<ProjectRunError>,
}

#[derive(Debug)]
pub enum ProjectRunError {
    Diagnostics(Vec<applepie_checker::ProjectDiagnostic>),
    Assumptions(Vec<applepie_checker::DependencyAssumption>),
    File { path: PathBuf, error: CliError },
}

impl std::fmt::Display for ProjectRunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Diagnostics(entries) => {
                for (index, entry) in entries.iter().enumerate() {
                    if index > 0 {
                        writeln!(f)?;
                    }
                    f.write_str(&entry.diagnostic.render(&entry.path.to_string_lossy()))?;
                }
                Ok(())
            }
            Self::Assumptions(assumptions) => {
                for (index, assumption) in assumptions.iter().enumerate() {
                    if index > 0 {
                        writeln!(f)?;
                    }
                    write!(
                        f,
                        "{}: cannot execute module '{}': {}",
                        assumption.interface_path.display(),
                        assumption.module,
                        assumption.reason.as_str()
                    )?;
                }
                Ok(())
            }
            Self::File { path, error } => f.write_str(&error.render(&path.to_string_lossy())),
        }
    }
}

impl std::error::Error for ProjectRunError {}

struct CompiledModule {
    id: String,
    path: PathBuf,
    program: Program,
}

fn compile_checked_project(
    project: &applepie_checker::project::CheckedProject,
) -> Result<Vec<CompiledModule>, ProjectRunError> {
    let analysis = project.analysis();
    if !analysis.diagnostics.is_empty() {
        return Err(ProjectRunError::Diagnostics(analysis.diagnostics.clone()));
    }
    let assumptions: Vec<_> = analysis.assumptions().cloned().collect();
    if !assumptions.is_empty() {
        return Err(ProjectRunError::Assumptions(assumptions));
    }
    project
        .modules()
        .map(|(module, path, input)| {
            let wrap_error = |error| ProjectRunError::File {
                path: path.to_owned(),
                error,
            };
            let input = input.map_err(|error| wrap_error(input_error(error)))?;
            let program = applepie_compiler::checked::compile(&input)
                .map_err(|error| wrap_error(checked_compile_error(error).1))?;
            Ok(CompiledModule {
                id: module.as_str().to_owned(),
                path: path.to_owned(),
                program,
            })
        })
        .collect()
}

/// Compile all retained executable trees before creating a VM, including
/// dependencies that would only initialize on a later import.
pub fn run_checked_project(
    project: &applepie_checker::project::CheckedProject,
) -> ProjectRunOutcome {
    run_checked_project_with_limits(project, None)
}

/// Run a fully checked project with optional limits shared by all its modules.
pub fn run_checked_project_with_limits(
    project: &applepie_checker::project::CheckedProject,
    limits: Option<ExecutionLimits>,
) -> ProjectRunOutcome {
    let modules = match compile_checked_project(project) {
        Ok(modules) => modules,
        Err(error) => {
            return ProjectRunOutcome {
                stdout: String::new(),
                error: Some(error),
            }
        }
    };
    let mut paths = std::collections::HashMap::new();
    let programs: Vec<_> = modules
        .into_iter()
        .map(|module| {
            paths.insert(module.id.clone(), module.path);
            (module.id, module.program)
        })
        .collect();
    let mut vm = limits.map_or_else(Vm::new, Vm::with_execution_limits);
    let error = vm
        .run_project(project.entry().as_str(), programs)
        .err()
        .map(|error| ProjectRunError::File {
            path: paths
                .remove(&error.module)
                .unwrap_or_else(|| PathBuf::from(error.module)),
            error: CliError::Vm(error.error),
        });
    ProjectRunOutcome {
        stdout: vm.take_output(),
        error,
    }
}

/// Disassemble the checked project in canonical module order without executing it.
pub fn disassemble_checked_project(
    project: &applepie_checker::project::CheckedProject,
) -> Result<String, ProjectRunError> {
    let modules = compile_checked_project(project)?;
    let mut output = String::new();
    let include_module_names = modules.len() > 1;
    for module in modules {
        if include_module_names {
            output.push_str(&format!("Module {}\n", module.id));
        }
        output.push_str(&disassemble_program(&module.program));
    }
    Ok(output)
}

/// Run the M8 static type checker over `source`, returning its diagnostics.
/// A clean result means the source is both valid ApplePie and type-correct.
pub fn check_source(source: &str) -> Vec<applepie_checker::Diagnostic> {
    applepie_checker::check_source(source)
}

/// Check a file or directory as one import-aware project.
pub fn check_project(path: &str) -> Result<applepie_checker::ProjectAnalysis, String> {
    check_project_with_options(path, None)
}

pub fn check_project_with_options(
    path: &str,
    python_version: Option<applepie_checker::PythonVersion>,
) -> Result<applepie_checker::ProjectAnalysis, String> {
    if let Some(manifest) = applepie_checker::discover_project_manifest(path) {
        return check_project_with_manifest_and_options(
            &manifest.to_string_lossy(),
            path,
            python_version,
        );
    }
    let mut options = applepie_checker::ProjectOptions::default();
    if let Some(version) = python_version {
        options.analysis_options.python_version = version;
    }
    applepie_checker::analyze_project_with(path, &options).map_err(|error| error.to_string())
}

/// Check through one explicitly selected `applepie.toml`.
pub fn check_project_with_manifest(
    manifest: &str,
    path: &str,
) -> Result<applepie_checker::ProjectAnalysis, String> {
    check_project_with_manifest_and_options(manifest, path, None)
}

pub fn check_project_with_manifest_and_options(
    manifest: &str,
    path: &str,
    python_version: Option<applepie_checker::PythonVersion>,
) -> Result<applepie_checker::ProjectAnalysis, String> {
    use std::path::Path;

    let config =
        applepie_checker::load_project_config(manifest).map_err(|error| error.to_string())?;
    let requested = Path::new(path);
    let canonical = requested
        .canonicalize()
        .map_err(|error| format!("cannot access {path}: {error}"))?;
    let entry = if canonical.is_file() {
        Some(canonical.as_path())
    } else {
        let manifest_root = config
            .manifest_path
            .parent()
            .expect("canonical manifest has parent");
        if canonical != manifest_root && !canonical.starts_with(&config.source_root) {
            return Err(format!(
                "entry {} is outside configured root project {}",
                canonical.display(),
                config.source_root.display()
            ));
        }
        None
    };
    let options = python_version.map(|python_version| applepie_checker::AnalysisOptions {
        python_version,
        interface_policy: if config.require_implementations {
            applepie_checker::InterfacePolicy::RequireImplementations
        } else {
            applepie_checker::InterfacePolicy::ReportAssumptions
        },
    });
    applepie_checker::analyze_configured_project_with_sources_and_options(
        &config,
        entry,
        &Default::default(),
        options.as_ref(),
    )
    .map_err(|error| error.to_string())
}

/// Resolve `path` into the list of files to check: itself if it is a file, or
/// every `*.py` file under a directory (recursively, sorted for stable
/// output). An error string describes an unreadable path.
pub fn collect_check_files(path: &str) -> Result<Vec<String>, String> {
    use std::fs;
    let meta = fs::metadata(path).map_err(|e| format!("cannot access {path}: {e}"))?;
    if meta.is_file() {
        return Ok(vec![path.to_string()]);
    }
    let mut out = Vec::new();
    walk_dir(path, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_dir(dir: &str, out: &mut Vec<String>) -> Result<(), String> {
    use std::fs;
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot read directory {dir}: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read entry in {dir}: {e}"))?;
        let p = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("cannot stat {}: {e}", p.display()))?;
        if file_type.is_dir() {
            walk_dir(&p.to_string_lossy(), out)?;
        } else if file_type.is_file() && p.extension().is_some_and(|e| e == "py") {
            out.push(p.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// Render a program's disassembly for the `--dis` flag.
pub fn disassemble_program(program: &Program) -> String {
    let mut out = String::from("== module ==\n");
    out.push_str(&disassemble(&program.module));
    for f in &program.functions {
        out.push_str(&format!("== {} ==\n", f.name));
        out.push_str(&disassemble(f));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_run_executes_annotated_function_and_assignment() {
        let source = "def add(x: int, y: int) -> int:\n    return x + y\nanswer: int = add(2, 3)\nprint(answer)\n";
        assert_eq!(run_checked_source(source).unwrap(), "5\n");
    }

    #[test]
    fn checked_outcome_keeps_output_before_runtime_error() {
        let outcome = run_checked_source_outcome("print('before')\nprint(1 / 0)\n");
        assert_eq!(outcome.stdout, "before\n");
        assert!(matches!(
            outcome.error,
            Some(CliError::Vm(VmError {
                kind: applepie_vm::VmErrorKind::ZeroDivisionError,
                ..
            }))
        ));
        let values = vec!["1"; 256].join(", ");
        let rejected = run_checked_source_outcome(&format!(
            "print('never')\ndef unused() -> list[int]:\n    return [{values}]\n"
        ));
        assert!(rejected.stdout.is_empty());
        assert!(matches!(rejected.error, Some(CliError::Unsupported(_))));
    }

    #[test]
    fn checked_raise_preserves_explicit_cause() {
        use applepie_vm::VmErrorKind;

        let source = "raise ValueError('outer') from TypeError('inner')\n";
        let outcome = run_checked_source_outcome(source);
        assert!(outcome.stdout.is_empty());
        let Some(CliError::Vm(VmError {
            kind:
                VmErrorKind::Raised {
                    class: "ValueError",
                    message,
                    cause: Some(cause),
                    suppress_context: true,
                },
            ..
        })) = outcome.error
        else {
            panic!("expected ValueError with explicit cause");
        };
        assert_eq!(message, "outer");
        assert_eq!(cause.span.line, 1);
        assert!(matches!(
            cause.kind,
            VmErrorKind::Raised {
                class: "TypeError",
                message,
                ..
            } if message == "inner"
        ));

        let from_none = run_checked_source_outcome("raise ValueError('x') from None\n");
        assert!(matches!(
            from_none.error,
            Some(CliError::Vm(VmError {
                kind: VmErrorKind::Raised {
                    class: "ValueError",
                    cause: None,
                    suppress_context: true,
                    ..
                },
                ..
            }))
        ));

        let chained = run_checked_source_outcome(
            "try:\n    raise ValueError('outer') from TypeError('inner')\nexcept ValueError as error:\n    raise RuntimeError('next') from error\n",
        );
        let Some(CliError::Vm(VmError {
            kind:
                VmErrorKind::Raised {
                    class: "RuntimeError",
                    cause: Some(cause),
                    ..
                },
            ..
        })) = chained.error
        else {
            panic!("expected chained RuntimeError");
        };
        assert_eq!(cause.span.line, 2);
        assert!(matches!(
            cause.kind,
            VmErrorKind::Raised {
                class: "ValueError",
                cause: Some(inner),
                ..
            } if matches!(inner.kind, VmErrorKind::Raised { class: "TypeError", .. })
        ));
    }

    #[test]
    fn checked_subscript_assignment_evaluates_value_first_in_function() {
        let source = "values: list[int] = [0]\ndef value() -> int:\n    print('value')\n    return 7\ndef index() -> int:\n    print('index')\n    return 0\ndef assign() -> None:\n    values[index()] = value()\nassign()\nprint(values[0])\n";
        assert_eq!(run_checked_source(source).unwrap(), "value\nindex\n7\n");
    }

    #[test]
    fn checked_run_rejects_type_errors_before_execution() {
        let source = "value: int = \"wrong\"\nprint(\"must not run\")\n";
        let error = run_checked_source(source).unwrap_err();
        assert!(matches!(&error, CliError::Check(_)));
        assert!(error.render("bad.py").contains("AP2010"));
    }

    #[test]
    fn checked_run_does_not_erase_default_arguments() {
        let source = "def value(x: int = 1) -> int:\n    return x\nprint(value())\n";
        assert!(applepie_checker::check_source(source).is_empty());
        assert_eq!(run_checked_source(source).unwrap(), "1\n");
    }

    #[test]
    fn checked_run_preserves_python_core_values() {
        let source = "x: int = 9223372036854775807 + 1\nprint(x, len('é'), 8 / 4)\nd: dict[str, int] = {'b': 1, 'a': 2}\nfor key in d:\n    print(key)\n";
        assert_eq!(
            run_checked_source(source).unwrap(),
            "9223372036854775808 1 2.0\nb\na\n"
        );
    }

    #[test]
    fn checked_run_binds_module_functions_in_source_order() {
        let source = "print(answer())\ndef answer() -> int:\n    return 42\n";
        assert!(matches!(
            run_checked_source(source),
            Err(CliError::Vm(VmError {
                kind: applepie_vm::VmErrorKind::NameError { name },
                ..
            })) if name == "answer"
        ));
        assert_eq!(
            run_checked_source("def answer() -> int:\n    return 42\nprint(answer())\n").unwrap(),
            "42\n"
        );
        let redefined = "def answer() -> int:\n    return 1\nprint(answer())\ndef answer() -> int:\n    return 2\nprint(answer())\n";
        assert_eq!(run_checked_source(redefined).unwrap(), "1\n2\n");
    }

    #[test]
    fn checked_ast_lowers_bare_annotations_and_pass() {
        let source = "x: int\nx = 2\ndef done() -> None:\n    pass\ndone()\nprint(x)\n";
        assert_eq!(run_checked_source(source).unwrap(), "2\n");
    }

    #[test]
    fn checked_for_loop_helpers_cannot_be_shadowed() {
        let source = "keys: int = 1\nlen: int = 2\nvalues: list[int] = [3, 4]\nfor value in values:\n    print(value)\n";
        assert_eq!(run_checked_source(source).unwrap(), "3\n4\n");
    }

    #[test]
    fn checked_for_loop_accepts_set_iterator() {
        let source = "values: set[int] = {1, 2}\ntotal: int = 0\nfor value in values:\n    total += value\nprint(total)\n";
        assert!(applepie_checker::check_source(source).is_empty());
        assert_eq!(run_checked_source(source).unwrap(), "3\n");
    }

    #[test]
    fn checked_ast_rejects_unsupported_before_execution() {
        let values = vec!["1"; 256].join(", ");
        for body in [
            format!("def unused() -> list[int]:\n    return [{values}]\n"),
            format!("if False:\n    print([{values}])\n"),
            format!("def unused(items: list[int] = [{values}]) -> int:\n    return len(items)\n"),
            format!("items: list[int] = []\nunused = [[{values}] for item in items]\n"),
        ] {
            let source = format!("print('must not run')\n{body}");
            assert!(applepie_checker::check_source(&source).is_empty());
            let outcome = run_checked_source_outcome(&source);
            assert!(outcome.stdout.is_empty());
            assert!(matches!(
                outcome.error,
                Some(CliError::Unsupported(UnsupportedCapability {
                    feature: "container, call, or unpack arity over 255",
                    ..
                }))
            ));
        }
        let source = "def identity(x: int) -> int:\n    return x\nprint(identity(*(1,)))\n";
        assert!(applepie_checker::check_source(source).is_empty());
        assert_eq!(run_checked_source(source).unwrap(), "1\n");
    }

    #[test]
    fn checked_ast_rejects_bytecode_operand_overflow() {
        let values = vec!["1"; 256].join(", ");
        let source = format!("print(len([{values}]))\n");
        assert!(applepie_checker::check_source(&source).is_empty());
        assert!(matches!(
            compile_checked_source(&source),
            Err(CliError::Unsupported(UnsupportedCapability {
                feature: "container, call, or unpack arity over 255",
                ..
            }))
        ));
    }

    #[test]
    fn error_render_has_file_line_col_and_message() {
        // `z` is unbound, so the analyser rejects the program before codegen
        // with E1001 pointing at the name use (line 2, col 7).
        let err = run_source("y = 1\nprint(z)").unwrap_err();
        assert_eq!(
            err.render("demo.py"),
            "demo.py:2:7: error[E1001]: unresolved name `z`"
        );
        assert_eq!(err.span().line, 2);
        assert_eq!(err.span().col, 7);
        assert_eq!(err.message(), "error[E1001]: unresolved name `z`");
    }

    #[test]
    fn analysis_rejects_before_codegen() {
        // M2 fixture: no bytecode and no VM run for a statically invalid
        // program — this is an analysis error, not a runtime NameError.
        let err = run_source("x = missing + 1").unwrap_err();
        assert_eq!(
            err.render("bad.py"),
            "bad.py:1:5: error[E1001]: unresolved name `missing`"
        );
    }

    #[test]
    fn analysis_reports_multiple_diagnostics() {
        let err = run_source("print(a)\nprint(b)").unwrap_err();
        assert_eq!(
            err.render("demo.py"),
            concat!(
                "demo.py:1:7: error[E1001]: unresolved name `a`\n",
                "demo.py:2:7: error[E1001]: unresolved name `b`",
            )
        );
        assert_eq!(err.span().line, 1);
    }

    #[test]
    fn runtime_name_error_still_renders() {
        // Analysis is textual: `y` is bound inside the (never-run) block, so
        // the program compiles and fails at runtime with a NameError.
        let err = run_source("if False:\n    y = 1\nprint(y)").unwrap_err();
        assert_eq!(
            err.render("demo.py"),
            "demo.py:3:1: NameError: name 'y' is not defined"
        );
    }

    #[test]
    fn lex_error_renders_position() {
        let err = run_source("print(@)").unwrap_err();
        assert_eq!(err.message(), "expected expression, found At");
        assert_eq!(
            err.render("bad.py"),
            "bad.py:1:7: expected expression, found At"
        );
    }

    #[test]
    fn parse_error_renders_position() {
        let err = run_source("x = ").unwrap_err();
        assert_eq!(
            err.render("bad.py"),
            "bad.py:1:5: expected expression, found Newline"
        );
    }

    #[test]
    fn expression_too_deep_is_compile_error() {
        // 1002 operands joined by `+` build a left-leaning AST 1001 deep, past
        // the compiler's MAX_EXPR_DEPTH guard (parens alone don't count).
        let source = std::iter::repeat_n("1", 1002)
            .collect::<Vec<_>>()
            .join(" + ");
        let err = compile_source(&source).unwrap_err();
        assert!(matches!(
            err,
            CliError::Compile(CompileError::ExpressionTooDeep { .. })
        ));
    }

    #[test]
    fn repl_state_persists_across_commands() {
        // Mirrors the REPL loop in main.rs: one persistent VM across commands,
        // with each command's analysis seeing prior commands' globals.
        let mut vm = Vm::new();
        for cmd in [
            "x = 5\n",
            "def f(a):\n    return a + x\n\n",
            "print(f(10))\n",
        ] {
            let predeclared: HashSet<String> = vm.global_names().map(str::to_string).collect();
            let program = compile_source_in(cmd, &predeclared).unwrap();
            vm.run_module(&program).unwrap();
        }
        assert_eq!(vm.take_output(), "15\n");
    }

    #[test]
    fn repl_recovers_after_runtime_error() {
        // A NameError must not leave the persistent VM mid-frame. The failing
        // command must pass analysis (a runtime NameError, not E1001).
        let mut vm = Vm::new();
        let ok = compile_source("x = 5\n").unwrap();
        vm.run_module(&ok).unwrap();
        let bad = compile_source("if False:\n    y = 1\nprint(y)\n").unwrap();
        assert!(vm.run_module(&bad).is_err());
        assert_eq!(vm.take_output(), "");
        let predeclared: HashSet<String> = vm.global_names().map(str::to_string).collect();
        let good = compile_source_in("print(x + 1)\n", &predeclared).unwrap();
        vm.run_module(&good).unwrap();
        assert_eq!(vm.take_output(), "6\n");
    }

    #[test]
    fn repl_rejects_unresolved_name_and_leaves_vm_untouched() {
        // Analysis failures print diagnostics and leave the VM untouched.
        let mut vm = Vm::new();
        let ok = compile_source("x = 5\n").unwrap();
        vm.run_module(&ok).unwrap();
        let err = compile_source("print(y)\n").unwrap_err();
        assert_eq!(err.message(), "error[E1001]: unresolved name `y`");
        let predeclared: HashSet<String> = vm.global_names().map(str::to_string).collect();
        let good = compile_source_in("print(x)\n", &predeclared).unwrap();
        vm.run_module(&good).unwrap();
        assert_eq!(vm.take_output(), "5\n");
    }

    #[test]
    fn disassemble_shows_module_and_function_sections() {
        let program = compile_source("def f(n):\n    return n\n").unwrap();
        let dis = disassemble_program(&program);
        assert!(dis.starts_with("== module ==\n"));
        assert!(dis.contains("== f =="));
    }

    // -- M3: closure fixtures ---------------------------------------------------

    #[test]
    fn closure_fixture_reads_mutated_upvalue() {
        // Strict-Python adaptation of a counter: no `nonlocal`, so the shared
        // cell is mutated by the enclosing frame and read by the closure.
        let src = concat!(
            "def make():\n",
            "    n = 0\n",
            "    def get():\n",
            "        return n\n",
            "    n = n + 5\n",
            "    return get\n",
            "g = make()\n",
            "print(g())\n",
        );
        assert_eq!(run_source(src).unwrap(), "5\n");
    }

    #[test]
    fn closure_fixture_shares_state() {
        let src = concat!(
            "def make():\n",
            "    x = 1\n",
            "    def a():\n",
            "        return x\n",
            "    def b():\n",
            "        return x\n",
            "    x = 2\n",
            "    return a() + b()\n",
            "print(make())\n",
        );
        assert_eq!(run_source(src).unwrap(), "4\n");
    }

    #[test]
    fn closure_fixture_lambda() {
        let src = concat!(
            "add = lambda a, b: a + b\n",
            "scale = lambda n: n * 3\n",
            "print(add(2, 3))\n",
            "print(scale(add(1, 1)))\n",
        );
        assert_eq!(run_source(src).unwrap(), "5\n6\n");
    }

    // -- M4: nonlocal/global fixtures -------------------------------------------

    #[test]
    fn nonlocal_counter_fixture() {
        let src = concat!(
            "def make_counter():\n",
            "    n = 0\n",
            "    def bump():\n",
            "        nonlocal n\n",
            "        n = n + 1\n",
            "        return n\n",
            "    return bump\n",
            "c = make_counter()\n",
            "print(c())\n",
            "print(c())\n",
            "print(c())\n",
        );
        assert_eq!(run_source(src).unwrap(), "1\n2\n3\n");
    }

    #[test]
    fn global_counter_fixture() {
        let src = concat!(
            "count = 0\n",
            "def inc():\n",
            "    global count\n",
            "    count = count + 1\n",
            "def read():\n",
            "    global count\n",
            "    return count\n",
            "inc()\n",
            "inc()\n",
            "print(read())\n",
        );
        assert_eq!(run_source(src).unwrap(), "2\n");
    }

    #[test]
    fn nonlocal_analysis_error_renders_e1004() {
        let err = run_source("def f():\n    nonlocal q\n").unwrap_err();
        assert_eq!(
            err.message(),
            "error[E1004]: no binding for nonlocal `q` found"
        );
    }

    #[test]
    fn repl_nonlocal_closure_across_commands() {
        // The persistent REPL VM keeps `c` across commands; the closure's cell
        // must outlive the `make` frame and accumulate across calls.
        let mut vm = Vm::new();
        for cmd in [
            "def make():\n    n = 0\n    def bump():\n        nonlocal n\n        n = n + 1\n        return n\n    return bump\n\n",
            "c = make()\n",
            "print(c())\n",
            "print(c())\n",
        ] {
            let predeclared: HashSet<String> = vm.global_names().map(str::to_string).collect();
            let program = compile_source_in(cmd, &predeclared).unwrap();
            vm.run_module(&program).unwrap();
        }
        assert_eq!(vm.take_output(), "1\n2\n");
    }

    // -- M5: list/dict fixtures -------------------------------------------------

    #[test]
    fn list_fixture() {
        let src = concat!(
            "nums = [3, 1, 4, 1, 5]\n",
            "total = 0\n",
            "for n in nums:\n",
            "    total = total + n\n",
            "print(total)\n",
            "nums[0] = 9\n",
            "print(nums[0])\n",
            "push(nums, 2)\n",
            "print(pop(nums))\n",
        );
        assert_eq!(run_source(src).unwrap(), "14\n9\n2\n");
    }

    #[test]
    fn dict_fixture() {
        let src = concat!(
            "scores = {\"alice\": 90, \"bob\": 80}\n",
            "scores[\"carol\"] = 70\n",
            "print(get(scores, \"alice\"))\n",
            "print(has(scores, \"dave\"))\n",
            "for k in keys(scores):\n",
            "    print(k)\n",
        );
        assert_eq!(run_source(src).unwrap(), "90\nFalse\nalice\nbob\ncarol\n");
    }

    #[test]
    fn list_index_error_renders() {
        let err = run_source("xs = [1]\nprint(xs[5])").unwrap_err();
        assert_eq!(
            err.render("demo.py"),
            "demo.py:2:1: IndexError: list index out of range"
        );
    }

    #[test]
    fn key_error_renders() {
        let err = run_source("d = {}\nprint(d[\"k\"])").unwrap_err();
        assert_eq!(
            err.render("demo.py"),
            "demo.py:2:1: KeyError: key Str(\"k\")"
        );
    }

    #[test]
    fn repl_list_state_across_commands() {
        let mut vm = Vm::new();
        for cmd in ["xs = [1, 2]\n", "push(xs, 3)\n", "print(len(xs))\n"] {
            let predeclared: HashSet<String> = vm.global_names().map(str::to_string).collect();
            let program = compile_source_in(cmd, &predeclared).unwrap();
            vm.run_module(&program).unwrap();
        }
        assert_eq!(vm.take_output(), "3\n");
    }

    // -- M6: tuple fixtures ----------------------------------------------------

    #[test]
    fn tuple_swap_fixture() {
        let src = concat!("a = 1\n", "b = 2\n", "a, b = b, a\n", "print(a, b)\n",);
        assert_eq!(run_source(src).unwrap(), "2 1\n");
    }

    #[test]
    fn multi_value_return_fixture() {
        let src = concat!(
            "def pair(n):\n",
            "    return n, n * 2\n",
            "x, y = pair(5)\n",
            "print(x, y)\n",
        );
        assert_eq!(run_source(src).unwrap(), "5 10\n");
    }

    #[test]
    fn tuple_dict_key_fixture() {
        let src = concat!(
            "grid = {}\n",
            "grid[(0, 0)] = \"origin\"\n",
            "grid[(1, 2)] = \"cell\"\n",
            "print(grid[(0, 0)])\n",
            "print(get(grid, (1, 2)))\n",
            "print(has(grid, (2, 2)))\n",
        );
        assert_eq!(run_source(src).unwrap(), "origin\ncell\nFalse\n");
    }

    #[test]
    fn for_over_list_of_tuples_fixture() {
        let src = concat!(
            "pairs = [(1, 2), (3, 4), (5, 6)]\n",
            "s = 0\n",
            "for a, b in pairs:\n",
            "    s = s + a * b\n",
            "print(s)\n",
        );
        assert_eq!(run_source(src).unwrap(), "44\n");
    }

    #[test]
    fn value_error_renders() {
        let err = run_source("a, b = 1, 2, 3").unwrap_err();
        assert_eq!(
            err.render("demo.py"),
            "demo.py:1:1: ValueError: too many values to unpack (expected 2)"
        );
    }

    // -- M7: container finishing fixtures --------------------------------------

    #[test]
    fn membership_fixture() {
        let src = concat!(
            "xs = [1, 2, 3]\n",
            "if 2 in xs:\n",
            "    print(\"two\")\n",
            "if 9 not in xs:\n",
            "    print(\"no nine\")\n",
            "print(\"ell\" in \"hello\")\n",
            "print(\"a\" in {\"a\": 1})\n",
        );
        assert_eq!(run_source(src).unwrap(), "two\nno nine\nTrue\nTrue\n");
    }

    #[test]
    fn ordering_fixture() {
        let src = concat!(
            "xs = [3, 1, 2]\n",
            // selection-sort style ordering via lexicographic comparison
            "print([1, 2] < [1, 3])\n",
            "print((2, 1) > (1, 9))\n",
        );
        assert_eq!(run_source(src).unwrap(), "True\nTrue\n");
    }

    #[test]
    fn concatenation_fixture() {
        let src = concat!(
            "a = [1, 2]\n",
            "b = [3, 4]\n",
            "c = a + b\n",
            "print(c)\n",
            "print(len(c))\n",
            "t = (1,) + (2, 3)\n",
            "print(t)\n",
        );
        assert_eq!(run_source(src).unwrap(), "[1, 2, 3, 4]\n4\n(1, 2, 3)\n");
    }

    // -- M8: static type checker ----------------------------------------------

    #[test]
    fn check_compliant_source_is_clean() {
        let src = "def add(x: int, y: int) -> int:\n    return x + y\nprint(add(1, 2))\n";
        assert_eq!(check_source(src), Vec::new());
    }

    #[test]
    fn check_reports_ap_diagnostics() {
        let diags = check_source("def f(x: int) -> int:\n    return \"a\"\n");
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].render("demo.py"),
            "demo.py:2:5: AP2020: return type str does not match declared int"
        );
    }

    #[test]
    fn check_rejects_any() {
        let diags = check_source("x: Any = 5\n");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code.code(), "AP1006");
    }

    #[test]
    fn collect_check_files_walks_directories() {
        let dir = std::env::temp_dir().join("applepie-check-walk-test");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join("a.py"), "x: int = 1\n").unwrap();
        std::fs::write(dir.join("skip.txt"), "not python\n").unwrap();
        std::fs::write(sub.join("b.py"), "x: int = 2\n").unwrap();
        std::fs::write(sub.join("c.py"), "x: int = 3\n").unwrap();

        let files = collect_check_files(&dir.to_string_lossy()).unwrap();
        // Only *.py files, recursively, sorted.
        let names: Vec<String> = files
            .iter()
            .map(|f| {
                f.trim_start_matches(&dir.to_string_lossy().to_string())
                    .trim_start_matches('/')
                    .to_string()
            })
            .collect();
        assert_eq!(names, ["a.py", "sub/b.py", "sub/c.py"]);
        assert!(files.iter().all(|f| f.ends_with(".py")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_check_files_single_file() {
        let dir = std::env::temp_dir().join("applepie-check-file-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("one.py");
        std::fs::write(&file, "x: int = 1\n").unwrap();
        let files = collect_check_files(&file.to_string_lossy()).unwrap();
        assert_eq!(files, vec![file.to_string_lossy().to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_project_supports_focused_relative_package_graphs() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applepie-cli-package-{nonce}"));
        let package = dir.join("pkg");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("__init__.py"), "marker: int = 1\n").unwrap();
        std::fs::write(package.join("values.py"), "value: int = 1\n").unwrap();
        let entry = package.join("entry.py");
        std::fs::write(&entry, "from .values import value\nanswer: int = value\n").unwrap();
        std::fs::write(dir.join("unrelated.py"), "broken: int = \"x\"\n").unwrap();

        let analysis = check_project(&entry.to_string_lossy()).unwrap();
        assert!(
            analysis.diagnostics.is_empty(),
            "{:?}",
            analysis.diagnostics
        );
        assert_eq!(
            analysis
                .files
                .iter()
                .map(|file| file.module.as_str())
                .collect::<Vec<_>>(),
            vec!["pkg", "pkg.entry", "pkg.values"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn focused_and_directory_checks_agree_on_expansion_diagnostics() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applepie-cli-expansion-{nonce}"));
        std::fs::create_dir_all(&dir).unwrap();
        let entry = dir.join("main.py");
        std::fs::write(
            &entry,
            concat!(
                "def emit(*, label: str) -> str:\n",
                "    return label\n",
                "options: dict[str, str] = {\"label\": \"x\"}\n",
                "value: str = emit(**options)\n",
            ),
        )
        .unwrap();

        let focused = check_project(&entry.to_string_lossy()).unwrap();
        let directory = check_project(&dir.to_string_lossy()).unwrap();
        let focused_messages = focused
            .diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.diagnostic.code.code(),
                    diagnostic.diagnostic.message.as_str(),
                )
            })
            .collect::<Vec<_>>();
        let directory_messages = directory
            .diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.diagnostic.code.code(),
                    diagnostic.diagnostic.message.as_str(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(focused_messages, directory_messages);
        assert_eq!(focused_messages[0].0, "AP1013");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn focused_and_directory_checks_agree_on_recursive_alias_cycles() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applepie-cli-alias-cycle-{nonce}"));
        std::fs::create_dir_all(&dir).unwrap();
        let entry = dir.join("main.py");
        std::fs::write(&entry, "type Left = Right\ntype Right = Left\n").unwrap();

        let focused = check_project(&entry.to_string_lossy()).unwrap();
        let directory = check_project(&dir.to_string_lossy()).unwrap();
        let messages = |analysis: &applepie_checker::ProjectAnalysis| {
            analysis
                .diagnostics
                .iter()
                .map(|diagnostic| {
                    (
                        diagnostic.diagnostic.code.code(),
                        diagnostic.diagnostic.message.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let focused_messages = messages(&focused);
        assert_eq!(focused_messages, messages(&directory));
        assert_eq!(focused_messages.len(), 2);
        assert!(
            focused_messages.iter().all(|(code, message)| {
                *code == "AP2001"
                    && message.contains("nonproductive recursive cycle")
                    && message.contains("main::Left")
                    && message.contains("main::Right")
            }),
            "{focused_messages:#?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn focused_and_directory_checks_agree_on_narrowing_invalidation() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("applepie-cli-narrowing-{nonce}"));
        std::fs::create_dir_all(&dir).unwrap();
        let entry = dir.join("main.py");
        std::fs::write(
            &entry,
            concat!(
                "from enum import Enum\n",
                "class State(Enum):\n",
                "    READY = 1\n",
                "    OK = 1\n",
                "    FAILED = 2\n",
                "def label(state: State) -> str:\n",
                "    if state == State.OK:\n",
                "        return \"ready\"\n",
                "    elif state == State.FAILED:\n",
                "        return \"failed\"\n",
                "class Box:\n",
                "    value: int | None\n",
                "def may_mutate(box: Box) -> None:\n",
                "    return None\n",
                "box: Box = Box()\n",
                "if box.value != None:\n",
                "    may_mutate(box)\n",
                "    stale: int = box.value\n",
            ),
        )
        .unwrap();

        let focused = check_project(&entry.to_string_lossy()).unwrap();
        let directory = check_project(&dir.to_string_lossy()).unwrap();
        let messages = |analysis: &applepie_checker::ProjectAnalysis| {
            analysis
                .diagnostics
                .iter()
                .map(|diagnostic| {
                    (
                        diagnostic.diagnostic.code.code(),
                        diagnostic.diagnostic.message.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let focused_messages = messages(&focused);
        assert_eq!(focused_messages, messages(&directory));
        assert_eq!(focused_messages.len(), 1);
        assert_eq!(focused_messages[0].0, "AP2010");
        assert!(focused_messages[0].1.contains("stale"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn check_project_discovers_manifest_and_explicit_manifest_rejects_outside_entry() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("applepie-cli-manifest-{nonce}"));
        let geometry = base.join("geometry");
        let orchard = base.join("orchard");
        std::fs::create_dir_all(geometry.join("src/geometry")).unwrap();
        std::fs::create_dir_all(orchard.join("src/orchard")).unwrap();
        std::fs::write(geometry.join("src/geometry/__init__.py"), "").unwrap();
        std::fs::write(
            geometry.join("src/geometry/api.py"),
            "def answer() -> int:\n    return 42\n",
        )
        .unwrap();
        std::fs::write(
            geometry.join("applepie.toml"),
            "[project]\nname = \"geometry\"\nsource-root = \"src\"\n",
        )
        .unwrap();
        std::fs::write(orchard.join("src/orchard/__init__.py"), "").unwrap();
        let entry = orchard.join("src/orchard/main.py");
        std::fs::write(
            &entry,
            "from geometry.api import answer\nvalue: int = answer()\n",
        )
        .unwrap();
        let manifest = orchard.join("applepie.toml");
        std::fs::write(
            &manifest,
            concat!(
                "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
                "\n[dependencies]\ngeometry = { path = \"../geometry\" }\n",
            ),
        )
        .unwrap();

        let analysis = check_project(&entry.to_string_lossy()).unwrap();
        assert!(
            analysis.diagnostics.is_empty(),
            "{:#?}",
            analysis.diagnostics
        );
        let outside = check_project_with_manifest(
            &manifest.to_string_lossy(),
            &geometry.join("src/geometry/api.py").to_string_lossy(),
        )
        .unwrap_err();
        assert!(outside.contains("outside configured root project"));
        let _ = std::fs::remove_dir_all(base);
    }
}
