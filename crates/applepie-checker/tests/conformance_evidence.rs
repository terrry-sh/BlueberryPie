//! Runnable, adapted evidence for the pinned typing conformance case maps.

use std::fs;
use std::path::{Path, PathBuf};

use applepie_checker::{analyze_project, check_source};

const EVIDENCE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/evidence");

fn expectation(source: &str, name: &str) -> Vec<String> {
    let value = source
        .lines()
        .find_map(|line| line.trim().strip_prefix("# expect:"))
        .unwrap_or_else(|| panic!("{name}: missing # expect: header"))
        .trim();
    if value == "ok" {
        Vec::new()
    } else {
        value.split_whitespace().map(str::to_owned).collect()
    }
}

fn python_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "py"))
        .collect::<Vec<_>>();
    files.sort();
    files
}

#[test]
fn standalone_adapted_evidence_matches_exact_diagnostics() {
    let root = Path::new(EVIDENCE_DIR);
    let files = python_files(root);
    assert!(!files.is_empty(), "no standalone conformance evidence");
    let mut failures = Vec::new();
    for path in files {
        let source = fs::read_to_string(&path).unwrap();
        let expected = expectation(&source, &path.display().to_string());
        let actual = check_source(&source)
            .into_iter()
            .map(|diagnostic| diagnostic.code.code().to_owned())
            .collect::<Vec<_>>();
        if actual != expected {
            failures.push(format!(
                "{}: expected {expected:?}, got {actual:?}",
                path.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn adapted_project_evidence_matches_exact_diagnostics() {
    let root = Path::new(EVIDENCE_DIR);
    let mut projects = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    projects.sort();
    assert!(!projects.is_empty(), "no project conformance evidence");
    let mut failures = Vec::new();
    for project in projects {
        let main = project.join("main.py");
        let source = fs::read_to_string(&main).unwrap();
        let expected = expectation(&source, &main.display().to_string());
        let analysis = analyze_project(&main).unwrap();
        let actual = analysis
            .diagnostics
            .iter()
            .map(|entry| entry.diagnostic.code.code().to_owned())
            .collect::<Vec<_>>();
        if actual != expected {
            failures.push(format!(
                "{}: expected {expected:?}, got {actual:?}",
                main.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
