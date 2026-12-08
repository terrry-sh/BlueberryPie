//! Deterministic, bounded host-only fuzz smoke coverage for M42.

#![forbid(unsafe_code)]

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use applepie_checker::{
    analyze_configured_project_controlled, analyze_controlled, load_project_config, AnalysisLimits,
    AnalysisOptions, CancellationToken,
};
use applepie_lsp::jsonrpc::read_message;
use serde_json::json;

const DEFAULT_SOURCE_CASES: usize = 512;
const DEFAULT_PROJECT_CASES: usize = 32;
const MAX_GENERATED_SOURCE_BYTES: usize = 8 * 1024;

fn main() {
    let cases = parse_cases();
    let limits = AnalysisLimits {
        max_source_bytes: MAX_GENERATED_SOURCE_BYTES,
        max_project_source_bytes: 64 * 1024,
        max_project_files: 16,
        max_work_units: 50_000,
        max_diagnostics: 32,
    };
    let mut random = XorShift64::new(0x4150_504c_4550_4945);

    fuzz_sources(&mut random, cases, &limits);
    fuzz_frames(&mut random, cases);
    fuzz_projects(&mut random, cases.min(DEFAULT_PROJECT_CASES), &limits);

    println!(
        "fuzz smoke: {cases} source, {cases} framing, {} project cases passed",
        cases.min(DEFAULT_PROJECT_CASES)
    );
}

fn parse_cases() -> usize {
    let mut args = std::env::args().skip(1);
    let Some(flag) = args.next() else {
        return DEFAULT_SOURCE_CASES;
    };
    assert_eq!(flag, "--cases", "usage: applepie-fuzz-smoke [--cases N]");
    let value = args
        .next()
        .expect("--cases requires a positive integer")
        .parse::<usize>()
        .expect("--cases requires a positive integer");
    assert!(value > 0, "--cases must be positive");
    assert!(
        args.next().is_none(),
        "usage: applepie-fuzz-smoke [--cases N]"
    );
    value
}

fn fuzz_sources(random: &mut XorShift64, cases: usize, limits: &AnalysisLimits) {
    let seeds = [
        "value: int = 1\n",
        "type Json = int | list[Json]\nvalue: Json = [1]\n",
        "def f[T](value: list[T]) -> T:\n    return value[0]\n",
        "from typing import TypeIs\ndef is_int(x: int | str) -> TypeIs[int]:\n    return isinstance(x, int)\n",
        "class Box[T]:\n    value: T\n",
    ];
    for index in 0..cases {
        let seed = seeds[index % seeds.len()];
        let source = mutate_ascii(random, seed.as_bytes(), MAX_GENERATED_SOURCE_BYTES);
        let _ = analyze_controlled(
            &source,
            &AnalysisOptions::default(),
            limits,
            &CancellationToken::new(),
        );
    }
}

fn fuzz_frames(random: &mut XorShift64, cases: usize) {
    for index in 0..cases {
        let bytes = if index % 4 == 0 {
            let body = json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {"nonce": random.next()},
            })
            .to_string();
            format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
        } else {
            let length = 1 + random.usize(384);
            (0..length)
                .map(|_| b'\n' + (random.next() % 85) as u8)
                .collect()
        };
        let _ = read_message(&mut Cursor::new(bytes));
    }
}

fn fuzz_projects(random: &mut XorShift64, cases: usize, limits: &AnalysisLimits) {
    let root = temporary_root();
    let package = root.join("src/pkg");
    fs::create_dir_all(&package).expect("create fuzz project");
    fs::write(package.join("__init__.py"), "").expect("write package initializer");
    fs::write(
        root.join("applepie.toml"),
        "[project]\nname = \"pkg\"\nsource-root = \"src\"\n",
    )
    .expect("write fuzz manifest");

    for _ in 0..cases {
        for module in 0..4 {
            let dependency = random.usize(4);
            let annotation = if random.next().is_multiple_of(2) {
                "int"
            } else {
                "str"
            };
            let literal = if random.next().is_multiple_of(2) {
                "1"
            } else {
                "\"value\""
            };
            let source = format!(
                "from pkg.m{dependency} import value as other\nvalue: {annotation} = {literal}\n"
            );
            fs::write(package.join(format!("m{module}.py")), source).expect("write fuzz module");
        }
        let config = load_project_config(root.join("applepie.toml")).expect("load fuzz manifest");
        let _ = analyze_configured_project_controlled(
            &config,
            None,
            &Default::default(),
            None,
            limits,
            &CancellationToken::new(),
        );
    }
    remove_project(&root);
}

fn mutate_ascii(random: &mut XorShift64, seed: &[u8], maximum: usize) -> String {
    let mut bytes = seed.to_vec();
    let edits = 1 + random.usize(24);
    for _ in 0..edits {
        match random.usize(3) {
            0 if !bytes.is_empty() => {
                let index = random.usize(bytes.len());
                bytes[index] = printable(random);
            }
            1 if !bytes.is_empty() => {
                let index = random.usize(bytes.len());
                bytes.remove(index);
            }
            _ if bytes.len() < maximum => {
                let index = random.usize(bytes.len() + 1);
                bytes.insert(index, printable(random));
            }
            _ => {}
        }
    }
    String::from_utf8(bytes).expect("generator emits ASCII")
}

fn printable(random: &mut XorShift64) -> u8 {
    const ALPHABET: &[u8] =
        b" abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_[](){}:,.|=+*-/'\\\n";
    ALPHABET[random.usize(ALPHABET.len())]
}

fn temporary_root() -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock before Unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "applepie-fuzz-smoke-{}-{nonce}",
        std::process::id()
    ))
}

fn remove_project(root: &Path) {
    if let Err(error) = fs::remove_dir_all(root) {
        panic!("cannot remove fuzz project {}: {error}", root.display());
    }
}

struct XorShift64(u64);

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }

    fn usize(&mut self, upper: usize) -> usize {
        debug_assert!(upper > 0);
        (self.next() % upper as u64) as usize
    }
}
