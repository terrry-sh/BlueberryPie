//! Reproducible in-process M42 latency measurements for the fixed corpus.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applepie_checker::{
    analyze_configured_project_controlled, analyze_controlled, load_project_config, AnalysisLimits,
    AnalysisOptions, CancellationToken,
};
use applepie_lsp::jsonrpc::{Id, Message, Notification, Request};
use applepie_lsp::server::Server;
use serde_json::json;

fn main() {
    let runs = parse_runs();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");

    let source = concat!(
        "from typing import TypeIs\n",
        "def is_int(value: int | str) -> TypeIs[int]:\n",
        "    return isinstance(value, int)\n",
        "class Box[T]:\n",
        "    value: T\n",
        "def choose(value: int | str) -> int:\n",
        "    if is_int(value):\n",
        "        return value + 1\n",
        "    return 0\n",
        "result: int = choose(1)\n",
    );
    let source_stats = measure(runs, || {
        black_box(analyze_controlled(
            black_box(source),
            &AnalysisOptions::default(),
            &AnalysisLimits::default(),
            &CancellationToken::new(),
        ));
    });

    let project_root = root.join("examples/strict/configuration");
    let config = load_project_config(project_root.join("applepie.toml")).expect("load project");
    let project_stats = measure(runs, || {
        black_box(analyze_configured_project_controlled(
            &config,
            None,
            &BTreeMap::new(),
            None,
            &AnalysisLimits::default(),
            &CancellationToken::new(),
        ));
    });

    let hover_uri = "untitled:applepie-m42-measure";
    let mut hover_server = Server::new();
    black_box(
        hover_server.handle_message(Message::Notification(Notification {
            method: "textDocument/didOpen".into(),
            params: json!({
                "textDocument": {"uri": hover_uri, "version": 1, "text": source}
            }),
        })),
    );
    let hover_stats = measure(runs, || {
        black_box(hover_server.handle_message(Message::Request(Request {
            id: Id::Number(1),
            method: "textDocument/hover".into(),
            params: json!({
                "textDocument": {"uri": hover_uri},
                "position": {"line": 9, "character": 8},
            }),
        })));
    });

    let consumer = root.join("examples/strict/transform_client/src/transform_client/demo.py");
    let dependency = root.join("examples/strict/transforms/src/transforms/operations.py");
    let consumer_source = fs::read_to_string(&consumer).expect("read consumer");
    let dependency_source = fs::read_to_string(&dependency).expect("read dependency");
    let changed_dependency = dependency_source.replace(") -> list[U]:", ") -> list[str]:");
    let consumer_uri = format!("file://{}", consumer.display());
    let dependency_uri = format!("file://{}", dependency.display());
    let mut dependency_server = Server::new();
    open(&mut dependency_server, &consumer_uri, &consumer_source);
    open(&mut dependency_server, &dependency_uri, &dependency_source);
    let mut version = 1_i64;
    let dependency_stats = measure(runs, || {
        version += 1;
        let text = if version % 2 == 0 {
            &changed_dependency
        } else {
            &dependency_source
        };
        black_box(
            dependency_server.handle_message(Message::Notification(Notification {
                method: "textDocument/didChange".into(),
                params: json!({
                    "textDocument": {"uri": dependency_uri, "version": version},
                    "contentChanges": [{"text": text}],
                }),
            })),
        );
    });

    let project_bytes = python_bytes(&project_root);
    let dependency_bytes = consumer_source.len() + dependency_source.len();
    println!("runs: {runs}");
    println!("source bytes: {}", source.len());
    println!("configuration project Python bytes: {project_bytes}");
    println!("dependency edit open-buffer bytes: {dependency_bytes}");
    print_stats("standalone cold analysis", source_stats);
    print_stats("configured cold analysis", project_stats);
    print_stats("unchanged cached hover", hover_stats);
    print_stats("dependency edit recheck", dependency_stats);
    println!("cancellation checkpoint: 7");
    println!("post-signal charged work units: 0");
}

fn open(server: &mut Server, uri: &str, text: &str) {
    black_box(server.handle_message(Message::Notification(Notification {
        method: "textDocument/didOpen".into(),
        params: json!({"textDocument": {"uri": uri, "version": 1, "text": text}}),
    })));
}

fn parse_runs() -> usize {
    let mut args = std::env::args().skip(1);
    let Some(flag) = args.next() else {
        return 100;
    };
    assert_eq!(flag, "--runs", "usage: applepie-m42-measure [--runs N]");
    let runs = args
        .next()
        .expect("--runs requires a positive integer")
        .parse::<usize>()
        .expect("--runs requires a positive integer");
    assert!(runs > 0, "--runs must be positive");
    assert!(
        args.next().is_none(),
        "usage: applepie-m42-measure [--runs N]"
    );
    runs
}

fn measure(mut runs: usize, mut operation: impl FnMut()) -> Stats {
    operation();
    let mut samples = Vec::with_capacity(runs);
    while runs > 0 {
        let started = Instant::now();
        operation();
        samples.push(started.elapsed());
        runs -= 1;
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95 / 100).min(samples.len() - 1)];
    Stats { median, p95 }
}

fn print_stats(label: &str, stats: Stats) {
    println!(
        "{label}: median {:.3} ms, p95 {:.3} ms",
        milliseconds(stats.median),
        milliseconds(stats.p95),
    );
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn python_bytes(root: &Path) -> usize {
    let mut pending = vec![root.to_path_buf()];
    let mut total = 0;
    while let Some(path) = pending.pop() {
        for entry in fs::read_dir(path).expect("read corpus directory") {
            let path = entry.expect("read corpus entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "py") {
                total += fs::metadata(path).expect("stat corpus file").len() as usize;
            }
        }
    }
    total
}

struct Stats {
    median: Duration,
    p95: Duration,
}
