//! Host gate for the same case metadata and portable worker used on iOS.
use applepie_functional::{observe, Request};
use std::path::{Path, PathBuf};

fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.file_name().unwrap() == "case.toml" {
            files.push(path);
        }
    }
}

#[test]
fn checked_functional_catalogue() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/runtime");
    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    assert!(files.len() >= 49);
    for path in files {
        let case: toml::Value = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        let id = case["id"].as_str().unwrap();
        let folder = path.parent().unwrap();
        let source =
            std::fs::read_to_string(folder.join(case["source"].as_str().unwrap())).unwrap();
        let stdout =
            std::fs::read_to_string(folder.join(case["stdout"].as_str().unwrap())).unwrap();
        let observed = if case["state"].as_str() == Some("known_gap") {
            &case["gap"]["observed"]
        } else {
            &case
        };
        let expected_stdout = if case["state"].as_str() == Some("known_gap") {
            std::fs::read_to_string(folder.join(observed["stdout"].as_str().unwrap())).unwrap()
        } else {
            stdout
        };
        let actual = observe(Request {
            schema: 1,
            run_id: "rust-test".into(),
            case_id: id.into(),
            milestone: case["milestone"].as_integer().unwrap() as u8,
            platform: "host".into(),
            source,
            supplements: case
                .get("supplements")
                .and_then(toml::Value::as_array)
                .map(|v| v.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
                .unwrap_or_default(),
        })
        .unwrap();
        assert_eq!(
            actual.outcome,
            observed["outcome"].as_str().unwrap(),
            "{id}: {}",
            actual.detail
        );
        assert_eq!(actual.stdout, expected_stdout, "{id}");
        if let Some(supplements) = case.get("supplements").and_then(toml::Value::as_array) {
            for supplement in supplements {
                assert_eq!(
                    actual.supplements[supplement.as_str().unwrap()],
                    true,
                    "{id}"
                );
            }
        }
        if actual.outcome == "runtime_error" {
            let expected = &observed["exception"];
            assert_eq!(
                actual.detail["class"],
                expected["class"].as_str().unwrap(),
                "{id}"
            );
            assert_eq!(
                actual.detail["line"],
                expected["line"].as_integer().unwrap(),
                "{id}"
            );
        }
        if actual.outcome == "capability_error" {
            let expected = &observed["capability"];
            assert_eq!(
                actual.detail["feature"],
                expected["feature"].as_str().unwrap(),
                "{id}"
            );
            assert_eq!(
                actual.detail["line"],
                expected["line"].as_integer().unwrap(),
                "{id}"
            );
        }
        if actual.outcome == "analysis_error" {
            let expected = observed["diagnostics"].as_array().unwrap();
            let got = actual.detail["diagnostics"].as_array().unwrap();
            assert_eq!(expected.len(), got.len(), "{id}");
            for (a, b) in expected.iter().zip(got) {
                assert_eq!(b["code"], a["code"].as_str().unwrap(), "{id}");
                assert_eq!(b["line"], a["line"].as_integer().unwrap(), "{id}");
            }
        }
    }
}
