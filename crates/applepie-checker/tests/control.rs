use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use applepie_checker::{
    analyze_configured_project, analyze_configured_project_controlled, analyze_configured_snapshot,
    analyze_controlled, analyze_project_controlled, capture_configured_project, check_source,
    load_project_config, Acceptance, AnalysisLimits, AnalysisOptions, AnalysisOutcome,
    CancellationToken, DiagnosticCode, LimitKind, ProjectOptions,
};

fn project_dir(name: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("applepie-control-{name}-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn controlled_source_analysis_distinguishes_every_terminal_state() {
    let options = AnalysisOptions::default();
    let cancellation = CancellationToken::new();

    let outcome = analyze_controlled(
        "value: int = 1\n",
        &options,
        &AnalysisLimits::default(),
        &cancellation,
    );
    let AnalysisOutcome::Complete(analysis) = outcome else {
        panic!("ordinary source analysis did not complete")
    };
    assert!(analysis.diagnostics.is_empty());

    cancellation.cancel();
    assert!(matches!(
        analyze_controlled(
            "value: int = 1\n",
            &options,
            &AnalysisLimits::default(),
            &cancellation,
        ),
        AnalysisOutcome::Cancelled
    ));

    let invalid_limits = AnalysisLimits {
        max_source_bytes: usize::MAX,
        ..AnalysisLimits::default()
    };
    assert!(matches!(
        analyze_controlled(
            "value: int = 1\n",
            &options,
            &invalid_limits,
            &CancellationToken::new(),
        ),
        AnalysisOutcome::Failed(_)
    ));
}

#[test]
fn source_work_and_diagnostic_limits_abort_without_partial_analysis() {
    let options = AnalysisOptions::default();
    let cancellation = CancellationToken::new();

    let source_limited = AnalysisLimits {
        max_source_bytes: 4,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) =
        analyze_controlled("value: int = 1\n", &options, &source_limited, &cancellation)
    else {
        panic!("source-byte limit did not stop analysis")
    };
    assert_eq!(limit.kind, LimitKind::SourceBytes);
    assert_eq!(limit.limit, 4);
    assert_eq!(limit.observed, 15);

    let work_limited = AnalysisLimits {
        max_work_units: 1,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) =
        analyze_controlled("value: int = 1\n", &options, &work_limited, &cancellation)
    else {
        panic!("work-unit limit did not stop analysis")
    };
    assert_eq!(limit.kind, LimitKind::WorkUnits);
    assert!(limit.observed > limit.limit);

    let diagnostic_limited = AnalysisLimits {
        max_diagnostics: 0,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) =
        analyze_controlled("missing\n", &options, &diagnostic_limited, &cancellation)
    else {
        panic!("diagnostic limit did not stop analysis")
    };
    assert_eq!(limit.kind, LimitKind::Diagnostics);
    assert_eq!(limit.limit, 0);
    assert_eq!(limit.observed, 1);
}

#[test]
fn nested_comprehension_clauses_obey_the_shared_work_limit() {
    let source = format!(
        "xs: list[int] = [1]\nout: list[int] = [x {}]\n",
        "for x in xs ".repeat(200)
    );
    let limits = AnalysisLimits {
        max_work_units: 800,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) = analyze_controlled(
        &source,
        &AnalysisOptions::default(),
        &limits,
        &CancellationToken::new(),
    ) else {
        panic!("nested comprehension escaped the work budget")
    };
    assert_eq!(limit.kind, LimitKind::WorkUnits);
}

#[test]
fn recursive_type_relations_charge_the_shared_work_budget() {
    let source = "value: list[list[int]] = [[\"bad\"]]\n";
    let stage_units = applepie_lexer::lex(source).unwrap().len() as u64 + 5;
    let limits = AnalysisLimits {
        // Admit lexing, parsing, validation, resolution, and entry into the
        // checker. The next unit must come from a type-relation checkpoint.
        max_work_units: stage_units,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) = analyze_controlled(
        source,
        &AnalysisOptions::default(),
        &limits,
        &CancellationToken::new(),
    ) else {
        panic!("recursive type relation bypassed the shared work budget")
    };
    assert_eq!(limit.kind, LimitKind::WorkUnits);
    assert_eq!(limit.limit, stage_units);
    assert_eq!(limit.observed, stage_units + 1);

    let AnalysisOutcome::Complete(analysis) = analyze_controlled(
        source,
        &AnalysisOptions::default(),
        &AnalysisLimits::default(),
        &CancellationToken::new(),
    ) else {
        panic!("ordinary relation analysis did not complete")
    };
    assert_eq!(analysis.diagnostics[0].code, DiagnosticCode::Ap2010);
}

#[test]
fn legacy_source_entry_point_reports_default_limit_instead_of_success() {
    let source = " ".repeat(AnalysisLimits::default().max_source_bytes + 1);
    let diagnostics = check_source(&source);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, DiagnosticCode::Ap0001);
    assert!(diagnostics[0]
        .message
        .contains("analysis resource limit exceeded"));
}

#[test]
fn controlled_project_analysis_bounds_discovery_and_aggregate_sources() {
    let dir = project_dir("project-limits");
    fs::write(dir.join("a.py"), "a: int = 1\n").unwrap();
    fs::write(dir.join("b.py"), "b: int = 2\n").unwrap();
    let options = ProjectOptions::default();
    let cancellation = CancellationToken::new();

    let file_limited = AnalysisLimits {
        max_project_files: 1,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) =
        analyze_project_controlled(&dir, &options, &file_limited, &cancellation)
    else {
        panic!("project file limit did not stop discovery")
    };
    assert_eq!(limit.kind, LimitKind::ProjectFiles);
    assert_eq!(limit.limit, 1);
    assert_eq!(limit.observed, 2);

    let byte_limited = AnalysisLimits {
        max_source_bytes: 100,
        max_project_source_bytes: 20,
        ..AnalysisLimits::default()
    };
    let AnalysisOutcome::Limited(limit) =
        analyze_project_controlled(&dir, &options, &byte_limited, &cancellation)
    else {
        panic!("aggregate source-byte limit did not stop loading")
    };
    assert_eq!(limit.kind, LimitKind::ProjectSourceBytes);
    assert_eq!(limit.limit, 20);
    assert_eq!(limit.observed, 22);

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn controlled_project_analysis_separates_cancellation_and_loading_failure() {
    let dir = project_dir("project-outcomes");
    fs::write(dir.join("main.py"), "value: int = 1\n").unwrap();
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        analyze_project_controlled(
            &dir,
            &ProjectOptions::default(),
            &AnalysisLimits::default(),
            &cancellation,
        ),
        AnalysisOutcome::Cancelled
    ));

    assert!(matches!(
        analyze_project_controlled(
            dir.join("missing.py"),
            &ProjectOptions::default(),
            &AnalysisLimits::default(),
            &CancellationToken::new(),
        ),
        AnalysisOutcome::Failed(_)
    ));

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn configured_overlays_share_the_project_limits() {
    let dir = project_dir("configured-overlay");
    let package = dir.join("src/orchard");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.py"), "").unwrap();
    let module = package.join("values.py");
    fs::write(&module, "value: int = 1\n").unwrap();
    fs::write(
        dir.join("applepie.toml"),
        "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
    )
    .unwrap();
    let config = load_project_config(&dir).unwrap();
    let canonical_module = module.canonicalize().unwrap();
    let sources = BTreeMap::from([(canonical_module.clone(), "value: int = 200\n".to_string())]);
    let limits = AnalysisLimits {
        max_source_bytes: 8,
        ..AnalysisLimits::default()
    };
    let outcome = analyze_configured_project_controlled(
        &config,
        Some(&canonical_module),
        &sources,
        None,
        &limits,
        &CancellationToken::new(),
    );
    let AnalysisOutcome::Limited(limit) = outcome else {
        panic!("configured overlay bypassed the source-byte limit")
    };
    assert_eq!(limit.kind, LimitKind::SourceBytes);
    assert_eq!(limit.limit, 8);

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn configured_snapshot_owns_sources_and_reapplies_execution_limits() {
    let dir = project_dir("configured-snapshot");
    let package = dir.join("src/orchard");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.py"), "").unwrap();
    let module = package.join("values.py");
    let source = "value: int = 1\n";
    fs::write(&module, source).unwrap();
    fs::write(
        dir.join("applepie.toml"),
        "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
    )
    .unwrap();
    let config = load_project_config(&dir).unwrap();
    let AnalysisOutcome::Complete(snapshot) = capture_configured_project(
        &config,
        Some(&module),
        &BTreeMap::new(),
        None,
        &AnalysisLimits::default(),
        &CancellationToken::new(),
    ) else {
        panic!("configured snapshot was not captured")
    };
    assert_eq!(snapshot.file_count(), 2);
    assert_eq!(snapshot.source_bytes(), source.len());

    fs::remove_file(&module).unwrap();
    let AnalysisOutcome::Complete(analysis) = analyze_configured_snapshot(
        &snapshot,
        &AnalysisLimits::default(),
        &CancellationToken::new(),
    ) else {
        panic!("snapshot analysis consulted the deleted source file")
    };
    assert_eq!(analysis.acceptance(), Acceptance::Checked);
    assert!(analyze_configured_project(&config, Some(&module)).is_err());

    let limited = AnalysisLimits {
        max_source_bytes: 4,
        ..AnalysisLimits::default()
    };
    assert!(matches!(
        analyze_configured_snapshot(&snapshot, &limited, &CancellationToken::new()),
        AnalysisOutcome::Limited(limit) if limit.kind == LimitKind::SourceBytes
    ));

    fs::remove_dir_all(dir).unwrap();
}
