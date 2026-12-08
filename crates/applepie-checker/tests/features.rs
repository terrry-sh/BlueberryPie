//! Feature-matrix integration tests (M8): every `tests/features/*.py` fixture is
//! real Python code that documents one ApplePie-supported (or rejected) language
//! feature. Each file declares its expected type-check outcome in a leading
//! `# expect:` line — `ok` (compliant, no diagnostics) or an ordered list of
//! `APxxxx` codes. The harness runs the full checker pipeline (`check_source`)
//! over each file and asserts the exact result, so the suite doubles as the
//! feature matrix behind STATIC_ANALYSER.md.
//!
//! Layout:
//!   pass/  — compliant programs, one per supported feature (expect: ok)
//!   fail/  — non-compliant or ill-typed programs, one per failure mode
//!            (expect: the exact AP codes the checker must emit, in order)

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use applepie_checker::check_source;

const FEATURES_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");

/// Every stable AP code the checker can emit today (diagnostics.rs). The
/// coverage test asserts each one is exercised by at least one `fail/`
/// fixture, and `parse_expect` rejects any unknown code.
///
/// Reserved codes the checker does not yet emit are deliberately excluded so
/// the coverage test stays honest about the *current* failure surface:
///   AP1003 — unannotated return type (superseded by return-type inference;
///            ambiguous inference is AP2022),
///   AP1004 — unannotated public variable (superseded by variable inference;
///            ambiguous inference is AP2012).
const ALL_CODES: &[&str] = &[
    "AP0001", "AP1001", "AP1002", "AP1005", "AP1006", "AP1007", "AP1008", "AP1009", "AP1010",
    "AP1011", "AP1012", "AP1013", "AP1014", "AP2001", "AP2002", "AP2010", "AP2011", "AP2012",
    "AP2020", "AP2021", "AP2022", "AP2030", "AP2031", "AP2032", "AP2040", "AP2041", "AP2042",
    "AP2050", "AP2060", "AP2101", "AP2102", "AP2103", "AP2104", "AP2201", "AP2202", "AP2203",
    "AP2204", "AP2205", "AP3001", "AP3003",
];

/// The expected type-check outcome a fixture declares.
#[derive(Debug, Clone)]
enum Expect {
    /// The file is compliant: `check_source` must return no diagnostics.
    Ok,
    /// The file must fail with exactly these codes, in this order.
    Codes(Vec<String>),
}

/// Read a fixture's `# expect:` header. The line must read `ok` or a
/// whitespace-separated list of `APxxxx` codes; anything else (including a
/// missing header) is a harness error so the documentation contract holds.
fn parse_expect(source: &str, name: &str) -> Expect {
    for line in source.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("# expect:") else {
            continue;
        };
        let rest = rest.trim();
        if rest == "ok" {
            return Expect::Ok;
        }
        let codes: Vec<String> = rest.split_whitespace().map(str::to_string).collect();
        assert!(
            !codes.is_empty(),
            "{name}: `# expect:` must be `ok` or a list of AP codes"
        );
        for c in &codes {
            assert!(
                ALL_CODES.contains(&c.as_str()),
                "{name}: unknown diagnostic code {c:?}"
            );
        }
        return Expect::Codes(codes);
    }
    panic!(
        "{name}: missing `# expect:` header — every fixture must declare its \
         expected type-check outcome"
    );
}

/// Recursively collect every `*.py` file under `dir`.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "py") {
            out.push(p);
        }
    }
}

/// Load every fixture under `subdir` as `(name, Expect)`, sorted for stable
/// output.
fn collect(subdir: &str) -> Vec<(String, Expect)> {
    let dir = Path::new(FEATURES_DIR).join(subdir);
    let mut files = Vec::new();
    walk(&dir, &mut files);
    files.sort();
    assert!(
        !files.is_empty(),
        "no feature fixtures under {}",
        dir.display()
    );
    files
        .into_iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let source = fs::read_to_string(&path).unwrap();
            let expect = parse_expect(&source, &name);
            (name, expect)
        })
        .collect()
}

/// Check every fixture in `subdir` and report mismatches.
fn check_features(subdir: &str) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, expect) in collect(subdir) {
        let source = fs::read_to_string(Path::new(FEATURES_DIR).join(subdir).join(&name)).unwrap();
        let actual: Vec<String> = check_source(&source)
            .iter()
            .map(|d| d.code.code().to_string())
            .collect();
        let expected: Vec<String> = match &expect {
            Expect::Ok => Vec::new(),
            Expect::Codes(codes) => codes.clone(),
        };
        if actual != expected {
            failures.push(format!(
                "{name}:\n  expected: {expected:?}\n  actual:   {actual:?}"
            ));
        }
    }
    failures
}

/// Every `pass/` fixture is compliant: the checker reports nothing.
#[test]
fn pass_fixtures_are_clean() {
    let failures = check_features("pass");
    assert!(
        failures.is_empty(),
        "{} pass fixture(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Every `fail/` fixture reports exactly the AP codes it documents.
#[test]
fn fail_fixtures_report_expected_codes() {
    let failures = check_features("fail");
    assert!(
        failures.is_empty(),
        "{} fail fixture(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The suite documents the whole current failure surface: every AP code the
/// checker can emit is exercised by at least one `fail/` fixture, and `fail/`
/// contains no `ok` files.
#[test]
fn every_diagnostic_code_is_documented_by_a_fail_fixture() {
    let mut covered: HashSet<&'static str> = HashSet::new();
    for (name, expect) in collect("fail") {
        match expect {
            Expect::Codes(codes) => {
                for c in &codes {
                    let c: &'static str = match ALL_CODES.iter().find(|k| **k == c) {
                        Some(k) => k,
                        None => unreachable!("parse_expect validated the code"),
                    };
                    covered.insert(c);
                }
            }
            Expect::Ok => panic!("{name}: fail/ fixtures must expect at least one AP code"),
        }
    }
    for code in ALL_CODES {
        assert!(
            covered.contains(code),
            "no fail/ fixture documents {code} — add one or prune it from ALL_CODES"
        );
    }
}

/// Opt-in: every fixture is *real* Python. When Python 3.15 is available on
/// the host, byte-compile each fixture with `-m py_compile` (redirecting
/// the `.pyc` output to a temp dir via `PYTHONPYCACHEPREFIX`) to prove the
/// fixtures are valid CPython syntax. Fixtures expecting `AP0001` are
/// excluded — they are parse failures in the ApplePie subset (e.g.
/// `fail/parse_error.py` is invalid Python, while `fail/is_non_none.py`
/// is valid Python whose identity operation ApplePie does not support). Skipped silently
/// when no compatible interpreter is available. `APPLEPIE_PYTHON` selects an
/// interpreter explicitly and is an error when it is not Python 3.15.
#[test]
fn fixtures_are_valid_cpython_python() {
    use std::process::Command;

    fn version(command: &str) -> Option<(u32, u32)> {
        let out = Command::new(command).arg("--version").output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let raw = text.split_whitespace().nth(1)?;
        let mut pieces = raw.split('.');
        Some((pieces.next()?.parse().ok()?, pieces.next()?.parse().ok()?))
    }

    let explicit = std::env::var("APPLEPIE_PYTHON").ok();
    let python = if let Some(command) = explicit {
        let found = version(&command).unwrap_or_else(|| {
            panic!("APPLEPIE_PYTHON={command:?} is not an executable Python interpreter")
        });
        assert!(
            found == (3, 15),
            "APPLEPIE_PYTHON={command:?} is Python {}.{}, but ApplePie fixtures require 3.15",
            found.0,
            found.1
        );
        command
    } else {
        let candidate = ["python3.15"]
            .into_iter()
            .find(|command| version(command) == Some((3, 15)));
        let Some(command) = candidate else {
            eprintln!("skipping fixtures_are_valid_cpython_python: Python 3.15 not available");
            return;
        };
        command.to_string()
    };

    let pycache = std::env::temp_dir().join("applepie-pycompile-cache");
    std::fs::create_dir_all(&pycache).unwrap();
    let mut failures = Vec::new();
    let mut count = 0;
    for subdir in ["pass", "fail"] {
        for (name, expect) in collect(subdir) {
            // Parse-error fixtures are intentionally not valid Python.
            if matches!(&expect, Expect::Codes(codes) if codes.iter().any(|c| c == "AP0001")) {
                continue;
            }
            count += 1;
            let path = Path::new(FEATURES_DIR).join(subdir).join(&name);
            let out = Command::new(&python)
                .args(["-m", "py_compile"])
                .arg(&path)
                .env("PYTHONPYCACHEPREFIX", &pycache)
                .output()
                .unwrap();
            if !out.status.success() {
                failures.push(format!("{name}:\n{}", String::from_utf8_lossy(&out.stderr)));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&pycache);
    assert!(count > 0, "no fixtures to byte-compile");
    assert!(
        failures.is_empty(),
        "{} fixture(s) are not valid CPython Python:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
