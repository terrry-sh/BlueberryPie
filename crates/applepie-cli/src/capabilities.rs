//! Compile-only inventory shared by the capability tool and acceptance gate.
//! Sources are retained so the controller fingerprints the exact compiled bytes.
use crate::{compile_checked_source_staged, CliError};
use applepie_token::Span;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct CompilationDiagnostic {
    pub code: Option<String>,
    pub message: String,
    pub span: Span,
}

#[derive(Debug)]
pub struct Compilation {
    pub path: String,
    pub source: String,
    pub stage: &'static str,
    pub outcome: &'static str,
    pub feature: Option<String>,
    pub diagnostics: Vec<CompilationDiagnostic>,
}

fn discover(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err(format!(
                "linked capability fixture: {}",
                entry.path().display()
            ));
        }
        if kind.is_dir() {
            discover(&entry.path(), files)?;
        } else if entry.path().extension().is_some_and(|ext| ext == "py") {
            files.push(entry.path());
        }
    }
    Ok(())
}

/// Discover and compile all pass fixtures, without executing any bytecode.
pub fn scan_pass_fixtures(root: &Path, workspace: &Path) -> Result<Vec<Compilation>, String> {
    let workspace = workspace.canonicalize().map_err(|e| e.to_string())?;
    if root.is_symlink() {
        return Err("linked capability fixture root".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if !root.starts_with(&workspace) {
        return Err("capability fixtures escape workspace".into());
    }
    let mut files = Vec::new();
    discover(&root, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err("empty capability fixture inventory".into());
    }
    let mut rows = Vec::new();
    for file in files {
        let path = file
            .strip_prefix(&workspace)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
        rows.push(compile_fixture(path, source));
    }
    Ok(rows)
}

/// Compile a retained source without executing it, including negative guard probes.
pub fn compile_fixture(path: String, source: String) -> Compilation {
    let mut row = Compilation {
        path,
        source,
        stage: "compile",
        outcome: "accepted",
        feature: None,
        diagnostics: vec![],
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile_checked_source_staged(&row.source)
    })) {
        Ok(Ok(_)) => {}
        Ok(Err((stage, error))) => {
            row.stage = stage;
            row.outcome = match stage {
                "analysis" => "analysis_error",
                "execution_input" => "execution_input_error",
                "capability" => "capability_error",
                _ => "compiler_error",
            };
            match error {
                CliError::Check(diagnostics) => {
                    row.diagnostics = diagnostics
                        .into_iter()
                        .map(|d| CompilationDiagnostic {
                            code: Some(d.code.code().into()),
                            message: d.message,
                            span: d.span,
                        })
                        .collect();
                    if row
                        .diagnostics
                        .iter()
                        .any(|d| d.message.starts_with("analysis failed before completion"))
                    {
                        row.outcome = "compiler_error";
                    }
                }
                error => {
                    if let CliError::Unsupported(capability) = &error {
                        row.feature = Some(capability.feature.into());
                    }
                    row.diagnostics.push(CompilationDiagnostic {
                        code: None,
                        message: error.message(),
                        span: error.span(),
                    });
                }
            }
        }
        Err(_) => {
            row.outcome = "compiler_error";
            row.diagnostics.push(CompilationDiagnostic {
                code: None,
                message: "checked compiler panicked".into(),
                span: Span::new(1, 1, 0),
            });
        }
    }
    row
}
