//! CLI batch-check integration (M8): `applepie check DIR` walks a directory
//! and reports every diagnostic. The feature-fixture tree doubles as its
//! integration input: `pass/` must come back completely clean, and every
//! `fail/` fixture must produce at least one diagnostic.

use std::fs;
use std::path::Path;

use applepie_cli::check_source;

fn features_dir(sub: &str) -> String {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let path = Path::new(manifest)
        .join("../applepie-checker/tests/features")
        .join(sub);
    fs::canonicalize(&path)
        .unwrap_or_else(|e| panic!("cannot resolve {}: {e}", path.display()))
        .to_string_lossy()
        .into_owned()
}

#[test]
fn cli_batch_pass_dir_is_clean() {
    let dir = features_dir("pass");
    let files = applepie_cli::collect_check_files(&dir).expect("walk pass/");
    assert!(
        files.len() > 50,
        "unexpectedly few fixtures: {}",
        files.len()
    );
    let mut failures = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let diags = check_source(&source);
        if !diags.is_empty() {
            let rendered: Vec<String> = diags.iter().map(|d| d.render(file)).collect();
            failures.push(format!("{}:\n  {}", file, rendered.join("\n  ")));
        }
    }
    assert!(
        failures.is_empty(),
        "{} pass fixture(s) produced diagnostics:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn cli_batch_fail_dir_always_reports() {
    let dir = features_dir("fail");
    let files = applepie_cli::collect_check_files(&dir).expect("walk fail/");
    assert!(
        files.len() > 100,
        "unexpectedly few fixtures: {}",
        files.len()
    );
    let mut silent = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        if check_source(&source).is_empty() {
            silent.push(file.clone());
        }
    }
    assert!(
        silent.is_empty(),
        "{} fail fixture(s) checked clean:\n{}",
        silent.len(),
        silent.join("\n")
    );
}
