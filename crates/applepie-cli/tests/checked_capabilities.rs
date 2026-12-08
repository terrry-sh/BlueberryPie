use applepie_cli::capabilities::scan_pass_fixtures;
use std::path::Path;

/// The checker's acceptance fixtures establish the compiler capability gate.
/// They are compiled without executing them because some intentionally
/// contain nonterminating branches or functions that are never called.
#[test]
fn checker_pass_fixtures_reach_bytecode() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rows = scan_pass_fixtures(
        &workspace.join("crates/applepie-checker/tests/features/pass"),
        &workspace,
    )
    .unwrap();
    let failures: Vec<_> = rows
        .iter()
        .filter(|row| row.outcome != "accepted")
        .map(|row| format!("{}: {} {:?}", row.path, row.outcome, row.diagnostics))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn capability_scanner_compiles_nested_nonterminating_source_without_running_it() {
    let root =
        std::env::temp_dir().join(format!("applepie-capability-scan-{}", std::process::id()));
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::write(root.join("nested/loop.py"), "while True:\n    pass\n").unwrap();
    std::fs::write(root.join("bad.py"), "value: int = 'wrong'\n").unwrap();
    let rows = scan_pass_fixtures(&root, &root).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].outcome, "analysis_error");
    assert_eq!(rows[0].diagnostics[0].code.as_deref(), Some("AP2010"));
    assert_eq!(rows[1].path, "nested/loop.py");
    assert_eq!(rows[1].outcome, "accepted");
    std::fs::remove_dir_all(root).unwrap();
}
