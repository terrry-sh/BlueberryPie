//! Machine-readable compile-only scan. Never executes checker pass fixtures.
use applepie_cli::capabilities::{compile_fixture, scan_pass_fixtures, Compilation};
use serde_json::{json, Value};
use std::path::Path;

fn main() {
    let workspace = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let workspace = Path::new(&workspace);
    let root = workspace.join("crates/applepie-checker/tests/features/pass");
    match scan_pass_fixtures(&root, workspace) {
        Ok(rows) => {
            let rows: Vec<_> = rows.into_iter().map(serialize).collect();
            let probes = match read_probes() {
                Ok(probes) => probes,
                Err(error) => {
                    println!(
                        "{}",
                        json!({"schema": 1, "complete": false, "fixtures": rows, "infrastructure_error": error})
                    );
                    std::process::exit(1);
                }
            };
            println!(
                "{}",
                json!({"schema": 1, "complete": true, "fixtures": rows, "probes": probes})
            );
        }
        Err(error) => {
            println!(
                "{}",
                json!({"schema": 1, "complete": false, "infrastructure_error": error})
            );
            std::process::exit(1);
        }
    }
}

fn serialize(row: Compilation) -> Value {
    json!({"path": row.path, "source": row.source, "stage": row.stage,
        "outcome": row.outcome, "feature": row.feature,
        "diagnostics": row.diagnostics.into_iter().map(|d| json!({
            "code": d.code, "message": d.message, "line": d.span.line,
            "column": d.span.col, "offset": d.span.offset,
        })).collect::<Vec<_>>()})
}

fn read_probes() -> Result<Vec<Value>, String> {
    let Some(path) = std::env::args().nth(2) else {
        return Ok(vec![]);
    };
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let probes: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let probes = probes.as_array().ok_or("expected probe array")?;
    probes
        .iter()
        .map(|probe| {
            let object = probe.as_object().ok_or("invalid probe")?;
            if object.len() != 2 {
                return Err("unknown probe fields".into());
            }
            let path = probe["path"].as_str().ok_or("missing probe path")?;
            let source = probe["source"].as_str().ok_or("missing probe source")?;
            Ok(serialize(compile_fixture(path.into(), source.into())))
        })
        .collect()
}
