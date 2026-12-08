use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use applepie_checker::{
    analyze_project_with, analyze_with_options, Acceptance, AnalysisOptions, Diagnostic,
    ProjectOptions, PythonVersion, TypeMap,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Catalogue {
    cases: Vec<EvidenceCase>,
}

#[derive(Deserialize)]
struct EvidenceCase {
    id: String,
    path: String,
    analysis: Option<String>,
    profiles: Vec<String>,
    applepie_result: String,
    #[serde(default)]
    diagnostics: Vec<ExpectedDiagnostic>,
    #[serde(default)]
    types: Vec<ExpectedType>,
    acceptance: Option<String>,
    assumptions: Option<Vec<ExpectedAssumption>>,
    state: Option<String>,
    observed_result: Option<String>,
    #[serde(default)]
    observed_diagnostics: Vec<ExpectedDiagnostic>,
}

#[derive(Deserialize)]
struct ExpectedDiagnostic {
    file: Option<String>,
    code: String,
    range: String,
    context: String,
    context_occurrence: Option<usize>,
    range_occurrence: Option<usize>,
}

#[derive(Deserialize)]
struct ExpectedType {
    file: Option<String>,
    context: String,
    range: String,
    display: String,
    context_occurrence: Option<usize>,
    range_occurrence: Option<usize>,
}

#[derive(Deserialize)]
struct ExpectedAssumption {
    module: String,
    file: String,
    reason: String,
}

struct Observation {
    diagnostics: Vec<(PathBuf, Diagnostic)>,
    maps: BTreeMap<PathBuf, TypeMap>,
    acceptance: Option<Acceptance>,
    assumptions: Vec<(String, PathBuf, String)>,
}

fn anchor_offset(text: &str, anchor: &str, occurrence: Option<usize>, owner: &str) -> usize {
    let offsets = text
        .match_indices(anchor)
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    match occurrence {
        None => {
            assert_eq!(offsets.len(), 1, "{owner} anchor must be unique");
            offsets[0]
        }
        Some(occurrence) => {
            assert!(occurrence > 0, "{owner} occurrence must be one-based");
            *offsets
                .get(occurrence - 1)
                .unwrap_or_else(|| panic!("{owner} occurrence {occurrence} is missing"))
        }
    }
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn diagnostic_key(path: &Path, diagnostic: &Diagnostic) -> (PathBuf, String, u32, u32) {
    (
        path.to_path_buf(),
        diagnostic.code.code().to_string(),
        diagnostic.range().start,
        diagnostic.range().end,
    )
}

fn expected_diagnostic_key(
    root: &Path,
    case: &EvidenceCase,
    expected: &ExpectedDiagnostic,
) -> (PathBuf, String, u32, u32) {
    let path = root.join(expected.file.as_deref().unwrap_or(&case.path));
    let source = fs::read_to_string(&path).expect("read diagnostic source");
    let owner = format!("{} / {}", case.id, expected.code);
    let context_start = anchor_offset(
        &source,
        &expected.context,
        expected.context_occurrence,
        &owner,
    );
    let relative = anchor_offset(
        &expected.context,
        &expected.range,
        expected.range_occurrence,
        &owner,
    );
    let start = context_start + relative;
    let end = start + expected.range.len();
    assert_eq!(&source[start..end], expected.range, "{owner} spelling");
    (
        path,
        expected.code.clone(),
        u32::try_from(start).unwrap(),
        u32::try_from(end).unwrap(),
    )
}

fn assert_diagnostics(
    root: &Path,
    case: &EvidenceCase,
    actual: &[(PathBuf, Diagnostic)],
    expected: &[ExpectedDiagnostic],
    profile: &str,
) {
    let mut actual_keys = actual
        .iter()
        .map(|(path, diagnostic)| diagnostic_key(path, diagnostic))
        .collect::<Vec<_>>();
    let mut expected_keys = expected
        .iter()
        .map(|diagnostic| expected_diagnostic_key(root, case, diagnostic))
        .collect::<Vec<_>>();
    actual_keys.sort();
    expected_keys.sort();
    assert_eq!(actual_keys, expected_keys, "{} / {profile}", case.id);
}

fn assert_types(
    root: &Path,
    case: &EvidenceCase,
    maps: &BTreeMap<PathBuf, TypeMap>,
    profile: &str,
) {
    for expected in &case.types {
        let path = root.join(expected.file.as_deref().unwrap_or(&case.path));
        let source = fs::read_to_string(&path).expect("read type source");
        let owner = format!("{} / {profile} / type", case.id);
        let context_start = anchor_offset(
            &source,
            &expected.context,
            expected.context_occurrence,
            &owner,
        );
        let relative = anchor_offset(
            &expected.context,
            &expected.range,
            expected.range_occurrence,
            &owner,
        );
        let offset = u32::try_from(context_start + relative).unwrap();
        let (_, ty) = maps
            .get(&path)
            .unwrap_or_else(|| panic!("{owner}: missing type map for {}", path.display()))
            .type_range_at(offset)
            .unwrap_or_else(|| panic!("{owner}: no type at {}", offset));
        assert_eq!(ty.display(), expected.display, "{owner}");
    }
}

#[test]
fn catalogue_functional_contract() {
    let root = repository_root();
    let catalogue: Catalogue = toml::from_str(
        &fs::read_to_string(root.join("spec/evidence.toml")).expect("read evidence catalogue"),
    )
    .expect("parse evidence catalogue");
    let mut totals = BTreeMap::<String, (usize, usize)>::new();

    for case in catalogue.cases {
        let capability = case.id.split('.').next().unwrap().to_string();
        for profile in &case.profiles {
            let version = match profile.as_str() {
                "3.15" => PythonVersion::Py315,
                _ => panic!("{}: invalid profile {profile}", case.id),
            };
            let options = AnalysisOptions {
                python_version: version,
                ..AnalysisOptions::default()
            };
            let observation = match case.analysis.as_deref() {
                None | Some("source") => {
                    let path = root.join(&case.path);
                    let source =
                        fs::read_to_string(&path).expect("read standalone evidence source");
                    let analysis = analyze_with_options(&source, &options);
                    Observation {
                        diagnostics: analysis
                            .diagnostics
                            .into_iter()
                            .map(|diagnostic| (path.clone(), diagnostic))
                            .collect(),
                        maps: BTreeMap::from([(path, analysis.types)]),
                        acceptance: None,
                        assumptions: Vec::new(),
                    }
                }
                Some("project") => {
                    let project = analyze_project_with(
                        root.join(&case.path),
                        &ProjectOptions {
                            analysis_options: options,
                            ..ProjectOptions::default()
                        },
                    )
                    .unwrap_or_else(|error| panic!("{} project analysis failed: {error}", case.id));
                    let acceptance = project.acceptance();
                    let assumptions = project
                        .assumptions()
                        .map(|assumption| {
                            (
                                assumption.module.as_str().to_string(),
                                assumption.interface_path.clone(),
                                assumption.reason.as_str().to_string(),
                            )
                        })
                        .collect();
                    Observation {
                        diagnostics: project
                            .diagnostics
                            .into_iter()
                            .map(|entry| (entry.path, entry.diagnostic))
                            .collect(),
                        maps: project
                            .files
                            .into_iter()
                            .map(|file| (file.path, file.types))
                            .collect(),
                        acceptance: Some(acceptance),
                        assumptions,
                    }
                }
                Some(mode) => panic!("{} has unknown analysis mode {mode}", case.id),
            };
            if case.applepie_result == "accepted" && observation.diagnostics.is_empty() {
                let maps = observation.maps.values().collect::<Vec<_>>();
                let concrete = applepie_checker::monomorphize(&maps).unwrap_or_else(|error| {
                    panic!("{}: monomorphization failed: {error:?}", case.id)
                });
                assert!(concrete
                    .bindings
                    .iter()
                    .all(|binding| binding.ty.is_concrete()));
                assert!(concrete.functions.iter().all(|function| {
                    function.return_type.is_concrete()
                        && function
                            .parameters
                            .iter()
                            .all(|param| param.ty.is_concrete())
                }));
            }
            let actual = &observation.diagnostics;
            let observed_result = if actual.is_empty() {
                "accepted"
            } else {
                "rejected"
            };
            let state = case.state.as_deref().unwrap_or("active");
            match state {
                "active" => {
                    assert_eq!(
                        observed_result, case.applepie_result,
                        "{} / {profile}",
                        case.id
                    );
                    assert_diagnostics(&root, &case, actual, &case.diagnostics, profile);
                    assert_types(&root, &case, &observation.maps, profile);
                    if let Some(expected) = &case.acceptance {
                        assert_eq!(
                            observation.acceptance.map(Acceptance::as_str),
                            Some(expected.as_str()),
                            "{} / {profile} acceptance",
                            case.id
                        );
                    }
                    if let Some(expected) = &case.assumptions {
                        let mut wanted = expected
                            .iter()
                            .map(|assumption| {
                                (
                                    assumption.module.clone(),
                                    root.join(&assumption.file),
                                    assumption.reason.clone(),
                                )
                            })
                            .collect::<Vec<_>>();
                        let mut observed = observation.assumptions.clone();
                        wanted.sort();
                        observed.sort();
                        assert_eq!(observed, wanted, "{} / {profile} assumptions", case.id);
                    }
                    totals.entry(capability.clone()).or_default().0 += 1;
                }
                "xfail" => {
                    if observed_result == case.applepie_result {
                        let mut actual_keys = actual
                            .iter()
                            .map(|(path, diagnostic)| diagnostic_key(path, diagnostic))
                            .collect::<Vec<_>>();
                        let mut desired_keys = case
                            .diagnostics
                            .iter()
                            .map(|diagnostic| expected_diagnostic_key(&root, &case, diagnostic))
                            .collect::<Vec<_>>();
                        actual_keys.sort();
                        desired_keys.sort();
                        assert_ne!(
                            actual_keys, desired_keys,
                            "{} / {profile}: XPASS; promote this case",
                            case.id
                        );
                    }
                    assert_eq!(
                        observed_result,
                        case.observed_result.as_deref().unwrap(),
                        "{} / {profile}: unexpected result",
                        case.id
                    );
                    assert_diagnostics(&root, &case, actual, &case.observed_diagnostics, profile);
                    totals.entry(capability.clone()).or_default().1 += 1;
                }
                _ => panic!("{} has invalid state {state}", case.id),
            }
        }
    }
    let mut active_total = 0;
    let mut xfail_total = 0;
    for (capability, (active, xfail)) in totals {
        println!("{capability}: active={active} xfail={xfail} xpass=0 unexpected=0");
        active_total += active;
        xfail_total += xfail;
    }
    println!(
        "functional profile runs: active={active_total} xfail={xfail_total} xpass=0 unexpected=0"
    );
}
