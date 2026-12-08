use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PINNED_COMMIT: &str = "44f42629df028aebb783917a393172e4234ad2e7";
const SPEC_CHAPTERS: &[&str] = &[
    "type-system",
    "meta",
    "concepts",
    "annotations",
    "type-forms",
    "special-types",
    "generics",
    "qualifiers",
    "class-compat",
    "aliases",
    "literal",
    "protocol",
    "callables",
    "constructors",
    "overload",
    "exceptions",
    "dataclasses",
    "typeddict",
    "tuples",
    "namedtuples",
    "enums",
    "narrowing",
    "directives",
    "distributing",
    "historical",
    "glossary",
];

#[derive(Deserialize)]
struct Manifest {
    upstream: Upstream,
    sections: Vec<Section>,
    tests: Vec<ConformanceTest>,
}

#[derive(Deserialize)]
struct Upstream {
    repository: String,
    commit: String,
    python_profile: String,
    expected_test_count: usize,
    expected_section_count: usize,
}

#[derive(Deserialize)]
struct Section {
    id: String,
    profile: String,
    notes: String,
    evidence_cases: Vec<String>,
    diagnostic: Option<String>,
}

#[derive(Deserialize)]
struct ConformanceTest {
    name: String,
    result: String,
    case_map: String,
    notes: String,
    evidence_cases: Vec<String>,
}

#[derive(Deserialize)]
struct EvidenceCatalogue {
    cases: Vec<CatalogueEvidenceCase>,
    artifacts: Vec<EvidenceArtifact>,
}

#[derive(Deserialize)]
struct CatalogueEvidenceCase {
    id: String,
    path: String,
}

#[derive(Deserialize)]
struct EvidenceArtifact {
    id: String,
    path: String,
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("checker crate should live below the repository root")
        .to_path_buf()
}

fn read_manifest() -> Manifest {
    let path = repository_root().join("conformance/typing-spec.toml");
    let source = fs::read_to_string(&path).expect("typing-spec manifest should be readable");
    toml::from_str(&source).expect("typing-spec manifest should be valid TOML")
}

fn read_evidence_catalogue() -> BTreeMap<String, String> {
    let path = repository_root().join("spec/evidence.toml");
    let source = fs::read_to_string(&path).expect("evidence catalogue should be readable");
    let catalogue: EvidenceCatalogue =
        toml::from_str(&source).expect("evidence catalogue should be valid TOML");
    let mut artifacts = BTreeMap::new();
    for (id, path) in catalogue
        .cases
        .into_iter()
        .map(|case| (case.id, case.path))
        .chain(
            catalogue
                .artifacts
                .into_iter()
                .map(|artifact| (artifact.id, artifact.path)),
        )
    {
        assert!(
            artifacts.insert(id.clone(), path).is_none(),
            "duplicate evidence-case ID: {}",
            id
        );
    }
    artifacts
}

fn assert_evidence_resolves(entries: &[String], owner: &str, artifacts: &BTreeMap<String, String>) {
    assert!(!entries.is_empty(), "{owner} must name evidence");
    for entry in entries {
        let path = artifacts
            .get(entry)
            .unwrap_or_else(|| panic!("{owner} has unresolved evidence-case ID: {entry}"));
        assert!(
            repository_root().join(path).exists(),
            "{owner} evidence does not exist: {entry} -> {path}"
        );
    }
}

#[test]
fn manifest_is_complete_and_evidenced_offline() {
    let manifest = read_manifest();
    let evidence = read_evidence_catalogue();
    assert_eq!(
        manifest.upstream.repository,
        "https://github.com/python/typing.git"
    );
    assert_eq!(manifest.upstream.commit, PINNED_COMMIT);
    assert!(manifest.upstream.python_profile.contains("3.15"));
    assert_eq!(manifest.upstream.expected_test_count, 144);
    assert_eq!(manifest.tests.len(), manifest.upstream.expected_test_count);
    assert_eq!(
        manifest.upstream.expected_section_count,
        SPEC_CHAPTERS.len()
    );
    assert_eq!(manifest.sections.len(), SPEC_CHAPTERS.len());

    let expected_sections = SPEC_CHAPTERS
        .iter()
        .map(|name| (*name).to_owned())
        .collect::<BTreeSet<_>>();
    let actual_sections = manifest
        .sections
        .iter()
        .map(|section| section.id.clone())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual_sections, expected_sections);
    assert_eq!(
        actual_sections.len(),
        manifest.sections.len(),
        "duplicate section"
    );

    for section in &manifest.sections {
        assert!(
            matches!(
                section.profile.as_str(),
                "Supported" | "Partial" | "Excluded"
            ),
            "invalid profile status for {}: {}",
            section.id,
            section.profile
        );
        assert!(
            !section.notes.trim().is_empty(),
            "{} needs notes",
            section.id
        );
        assert_evidence_resolves(
            &section.evidence_cases,
            &format!("section {}", section.id),
            &evidence,
        );
        if section.profile == "Excluded" {
            let diagnostic = section
                .diagnostic
                .as_deref()
                .expect("excluded sections must name a stable diagnostic");
            assert!(
                diagnostic.starts_with("AP"),
                "invalid diagnostic {diagnostic}"
            );
        }
    }

    let mut names = BTreeSet::new();
    for test in &manifest.tests {
        assert!(
            names.insert(test.name.clone()),
            "duplicate test {}",
            test.name
        );
        assert!(
            matches!(test.result.as_str(), "Pass" | "Partial" | "Unsupported"),
            "invalid official result for {}: {}",
            test.name,
            test.result
        );
        assert!(!test.notes.trim().is_empty(), "{} needs notes", test.name);
        assert_evidence_resolves(
            &test.evidence_cases,
            &format!("test {}", test.name),
            &evidence,
        );
        let case_map = repository_root().join(&test.case_map);
        assert!(
            case_map.is_file(),
            "test {} case map does not exist: {}",
            test.name,
            test.case_map
        );
    }
    assert!(
        !fs::read_to_string(repository_root().join("conformance/typing-spec.toml"))
            .unwrap()
            .contains("Unaudited")
    );
}

#[test]
fn case_maps_and_report_logic_are_valid_offline() {
    let root = repository_root();
    let output = Command::new("python3")
        .args([
            root.join("scripts/typing-report.py").to_str().unwrap(),
            "--check",
            "--no-verify",
            "--self-test",
        ])
        .current_dir(&root)
        .output()
        .expect("python3 should run the offline typing audit validator");
    assert!(
        output.status.success(),
        "typing audit validation failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn collect_python_files(directory: &Path, output: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).expect("upstream conformance directory should be readable")
    {
        let entry = entry.expect("upstream directory entry should be readable");
        let path = entry.path();
        if path.is_dir() {
            collect_python_files(&path, output);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("py") {
            let name = path.file_name().unwrap().to_string_lossy();
            if !name.starts_with('_') {
                output.insert(name.into_owned());
            }
        }
    }
}

#[test]
fn manifest_exactly_matches_pinned_upstream_inventory_when_requested() {
    let Some(checkout) = std::env::var_os("APPLEPIE_TYPING_CONFORMANCE_DIR") else {
        return;
    };
    let checkout = PathBuf::from(checkout);
    let revision = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&checkout)
        .output()
        .expect("git should be available for the explicit conformance workflow");
    assert!(
        revision.status.success(),
        "could not inspect upstream revision"
    );
    assert_eq!(
        String::from_utf8_lossy(&revision.stdout).trim(),
        PINNED_COMMIT
    );

    let mut upstream = BTreeSet::new();
    collect_python_files(&checkout.join("conformance/tests"), &mut upstream);
    let manifest = read_manifest();
    let ledger = manifest
        .tests
        .into_iter()
        .map(|test| test.name)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        upstream.len(),
        144,
        "the pinned inventory changed unexpectedly"
    );
    assert_eq!(
        ledger, upstream,
        "manifest and pinned upstream inventory differ"
    );
}
