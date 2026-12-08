#!/usr/bin/env python3.15
"""Measure release CLI latency for the fixed reference projects."""

import argparse
import json
import platform
import statistics
import subprocess
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]
BINARY = ROOT / "target" / "release" / "applepie"
CASES = {
    "configuration": [ROOT / "examples/strict/configuration"],
    "transform_client": [
        ROOT / "examples/strict/transform_client",
        ROOT / "examples/strict/transforms",
    ],
}


def source_bytes(roots: list[Path]) -> int:
    return sum(path.stat().st_size for root in roots for path in root.rglob("*.py"))


parser = argparse.ArgumentParser()
parser.add_argument("--runs", type=int, default=100)
args = parser.parse_args()
if args.runs < 1:
    raise SystemExit("--runs must be positive")
if not BINARY.is_file():
    raise SystemExit("build first with: cargo build --release -p applepie-cli")

report: dict[str, object] = {
    "machine": platform.machine(),
    "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
    "runs": args.runs,
    "cases": {},
}
for name, roots in CASES.items():
    durations = []
    for _ in range(args.runs):
        start = time.perf_counter_ns()
        subprocess.run(
            [BINARY, "check", roots[0]],
            cwd=ROOT,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=True,
        )
        durations.append((time.perf_counter_ns() - start) / 1_000_000)
    ordered = sorted(durations)
    report["cases"][name] = {
        "source_bytes": source_bytes(roots),
        "median_ms": round(statistics.median(durations), 3),
        "p95_ms": round(ordered[max(0, (len(ordered) * 95 + 99) // 100 - 1)], 3),
        "min_ms": round(ordered[0], 3),
        "max_ms": round(ordered[-1], 3),
    }
print(json.dumps(report, indent=2, sort_keys=True))
