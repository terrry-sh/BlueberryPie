//! Import resolution and the module boundary (AP3xxx). Every import must
//! resolve to `typing` (a fixed allowlist), an ApplePie-checked module, or a
//! trusted interface; anything else is unresolved (STATIC_ANALYSER.md,
//! "Static import boundary").

#![forbid(unsafe_code)]

use crate::ast::{Module, Stmt};
use crate::control::WorkControl;
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use std::collections::HashSet;

/// The allowed `typing` surface. `Any` is deliberately excluded — its use is
/// an `AP1006` subset violation, never imported silently (TYPING_SPEC.md maps
/// every spec name to supported / excluded).
pub(crate) const TYPING_ALLOWLIST: &[&str] = &[
    "Protocol",
    "Final",
    "Callable",
    "List",
    "Set",
    "Dict",
    "Tuple",
    "Optional",
    "Union",
    "Literal",
    "Never",
    "NoReturn",
    "Self",
    "ClassVar",
    "Annotated",
    "TypeGuard",
    "TypeIs",
    "TypedDict",
    "Unpack",
    "Required",
    "NotRequired",
    "NamedTuple",
    "runtime_checkable",
];

/// Modules treated as ApplePie-checked or trusted interfaces. The checker
/// resolves imports against this fixed set for M8 (no filesystem machinery).
const TRUSTED_MODULES: &[&str] = &[];

/// Report `AP3xxx` import-boundary violations.
pub fn resolve_imports(module: &Module) -> Vec<Diagnostic> {
    resolve_imports_with(module, &HashSet::new())
}

pub(crate) fn resolve_imports_controlled(module: &Module, work: &WorkControl) -> Vec<Diagnostic> {
    resolve_imports_in_project_inner(module, &HashSet::new(), None, Some(work))
}

pub(crate) fn resolve_imports_with(
    module: &Module,
    project_modules: &HashSet<String>,
) -> Vec<Diagnostic> {
    resolve_imports_in_project_inner(module, project_modules, None, None)
}

pub(crate) fn resolve_imports_in_project_controlled(
    module: &Module,
    project_modules: &HashSet<String>,
    package: Option<&str>,
    work: &WorkControl,
) -> Vec<Diagnostic> {
    resolve_imports_in_project_inner(module, project_modules, package, Some(work))
}

fn resolve_imports_in_project_inner(
    module: &Module,
    project_modules: &HashSet<String>,
    package: Option<&str>,
    work: Option<&WorkControl>,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for stmt in &module.stmts {
        resolve_stmt(stmt, project_modules, package, &mut diags, work);
    }
    diags
}

fn resolve_stmt(
    stmt: &Stmt,
    project_modules: &HashSet<String>,
    package: Option<&str>,
    diags: &mut Vec<Diagnostic>,
    work: Option<&WorkControl>,
) {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return;
    }
    match stmt {
        Stmt::Import { names, span } => {
            for (module, _) in names {
                // `import typing` is allowed; other modules must be trusted.
                if module != "typing"
                    && !project_modules.contains(module)
                    && !TRUSTED_MODULES.contains(&module.as_str())
                {
                    diags.push(Diagnostic::new(
                        DiagnosticCode::Ap3001,
                        format!(
                            "unresolved import: '{module}' is neither `typing` nor a trusted interface"
                        ),
                        *span,
                    ));
                }
            }
        }
        Stmt::FromImport {
            import,
            names,
            span,
        } => {
            let module = if import.level == 0 {
                import.module.clone().unwrap_or_default()
            } else {
                let Some(package) = package else {
                    diags.push(Diagnostic::new(
                        DiagnosticCode::Ap3002,
                        "relative import is invalid in a top-level module",
                        *span,
                    ));
                    return;
                };
                let mut parts: Vec<&str> = package.split('.').collect();
                let ascents = usize::from(import.level - 1);
                if ascents >= parts.len() {
                    diags.push(Diagnostic::new(
                        DiagnosticCode::Ap3002,
                        "relative import escapes the source-root package boundary",
                        *span,
                    ));
                    return;
                }
                parts.truncate(parts.len() - ascents);
                let mut module = parts.join(".");
                if let Some(suffix) = &import.module {
                    module.push('.');
                    module.push_str(suffix);
                }
                module
            };
            let module = module.as_str();
            if module == "typing" {
                for (name, _) in names {
                    if name == "__star__" {
                        // Star import: already reported as AP1008 by the
                        // subset validator.
                        continue;
                    }
                    if !TYPING_ALLOWLIST.contains(&name.as_str()) {
                        diags.push(Diagnostic::new(
                            DiagnosticCode::Ap3003,
                            format!("'{name}' is not part of the allowed `typing` surface"),
                            *span,
                        ));
                    }
                }
            } else if module == "dataclasses" {
                for (name, _) in names {
                    if name == "__star__" {
                        continue;
                    }
                    if !matches!(name.as_str(), "dataclass" | "field" | "InitVar" | "KW_ONLY") {
                        diags.push(Diagnostic::new(
                            DiagnosticCode::Ap3003,
                            "only `dataclass`, `field`, `InitVar`, and `KW_ONLY` are allowed from `dataclasses`",
                            *span,
                        ));
                    }
                }
            } else if module == "enum" {
                for (name, _) in names {
                    if name == "__star__" {
                        continue;
                    }
                    if name != "Enum" {
                        diags.push(Diagnostic::new(
                            DiagnosticCode::Ap3003,
                            "only `Enum` is allowed from `enum`",
                            *span,
                        ));
                    }
                }
            } else if !project_modules.contains(module) && !TRUSTED_MODULES.contains(&module) {
                diags.push(Diagnostic::new(
                    DiagnosticCode::Ap3001,
                    format!(
                        "unresolved import: '{module}' is neither `typing` nor a trusted interface"
                    ),
                    *span,
                ));
            }
        }
        // Recurse into suites for imports nested in functions/classes.
        Stmt::If {
            then_body,
            elifs,
            else_body,
            ..
        } => {
            for b in then_body {
                resolve_stmt(b, project_modules, package, diags, work);
            }
            for (_, b) in elifs {
                for s in b {
                    resolve_stmt(s, project_modules, package, diags, work);
                }
            }
            if let Some(b) = else_body {
                for s in b {
                    resolve_stmt(s, project_modules, package, diags, work);
                }
            }
        }
        Stmt::While {
            body, else_body, ..
        }
        | Stmt::For {
            body, else_body, ..
        } => {
            for s in body {
                resolve_stmt(s, project_modules, package, diags, work);
            }
            if let Some(else_body) = else_body {
                for s in else_body {
                    resolve_stmt(s, project_modules, package, diags, work);
                }
            }
        }
        Stmt::With { body, .. } => {
            for s in body {
                resolve_stmt(s, project_modules, package, diags, work);
            }
        }
        Stmt::Try {
            body,
            handlers,
            else_body,
            finally_body,
            ..
        } => {
            for s in body {
                resolve_stmt(s, project_modules, package, diags, work);
            }
            for handler in handlers {
                for s in &handler.body {
                    resolve_stmt(s, project_modules, package, diags, work);
                }
            }
            for suite in [else_body, finally_body].into_iter().flatten() {
                for s in suite {
                    resolve_stmt(s, project_modules, package, diags, work);
                }
            }
        }
        Stmt::FunctionDef { body, .. } | Stmt::ClassDef { body, .. } => {
            for s in body {
                resolve_stmt(s, project_modules, package, diags, work);
            }
        }
        Stmt::TypeAlias { .. }
        | Stmt::AnnotatedAssign { .. }
        | Stmt::Assign { .. }
        | Stmt::ChainAssign { .. }
        | Stmt::AugAssign { .. }
        | Stmt::AugTargetAssign { .. }
        | Stmt::UnpackAssign { .. }
        | Stmt::PatternAssign { .. }
        | Stmt::Pass { .. }
        | Stmt::ScopeDecl { .. }
        | Stmt::Break { .. }
        | Stmt::Continue { .. }
        | Stmt::AttrAssign { .. }
        | Stmt::SubscriptAssign { .. }
        | Stmt::ExprStmt { .. }
        | Stmt::Return { .. }
        | Stmt::Raise { .. } => {}
        Stmt::Assert { .. } => {}
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;
    use crate::control::{AnalysisControl, AnalysisLimits, CancellationToken, ControlError};
    use crate::parser::parse_checked;

    #[test]
    fn import_resolution_walk_uses_the_shared_work_control() {
        let module = parse_checked("import missing\n").unwrap();
        let limits = AnalysisLimits {
            max_work_units: 0,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();

        assert!(resolve_imports_controlled(&module, &work).is_empty());
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("import resolution bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 0);
        assert_eq!(limit.observed, 1);
    }
}
