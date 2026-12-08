//! Golden-script harness (P6): every `tests/scripts/*.py` fixture pairs with
//! either a `.expected` file (success: exact stdout) or a `.error` file
//! (failure: the exact rendered message, without the `file:line:col` prefix,
//! which the CLI adds). These cover the M1 exit criteria: nested
//! `if`/`while`/`for`, recursion, shadowed locals/globals, truthiness, mixed
//! int/float arithmetic, and div-by-zero.

use std::fs;

use applepie_cli::run_source;

#[test]
fn golden_scripts() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/scripts");
    let mut failures: Vec<String> = Vec::new();
    let mut count = 0;

    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("py") {
            continue;
        }
        count += 1;
        let source = fs::read_to_string(&path).unwrap();
        let stem = path.with_extension("");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();

        match run_source(&source) {
            Ok(out) => {
                let expected = fs::read_to_string(stem.with_extension("expected"))
                    .unwrap_or_else(|_| panic!("missing {}.expected for {name}", stem.display()));
                if out != expected {
                    failures.push(format!(
                        "{name}:\n  expected: {expected:?}\n  actual:   {out:?}"
                    ));
                }
            }
            Err(e) => {
                let expected = fs::read_to_string(stem.with_extension("error"))
                    .unwrap_or_else(|_| panic!("missing {}.error for {name}", stem.display()));
                if e.message() != expected {
                    failures.push(format!(
                        "{name}:\n  expected error: {expected:?}\n  actual error:   {:?}",
                        e.message()
                    ));
                }
            }
        }
    }

    assert!(count > 0, "no golden scripts found in {dir}");
    assert!(
        failures.is_empty(),
        "{} golden fixture(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
