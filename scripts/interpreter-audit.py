#!/usr/bin/env python3
"""Compile-only capability inventory and content-bound semantic evidence audit."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import uuid

import functional
from interpreter_evidence import ROOT, case_digest, checkout, fingerprint

REGISTRY = ROOT / "spec/interpreter/coverage.toml"
PASS_ROOT = ROOT / "crates/applepie-checker/tests/features/pass"
COMPILER = ROOT / "crates/applepie-compiler/src/checked.rs"
ID = re.compile(r"^[a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)+$")


def fail(message: str) -> None:
    raise ValueError(message)


def local_path(value: str) -> Path:
    if not isinstance(value, str) or not value or "\\" in value:
        fail(f"invalid evidence path {value!r}")
    path = Path(value)
    if path.is_absolute() or ".." in path.parts or str(path) != value:
        fail(f"escaping or noncanonical evidence path {value!r}")
    resolved = ROOT / path
    if not resolved.is_file() or resolved.is_symlink() or not resolved.resolve().is_relative_to(ROOT.resolve()):
        fail(f"missing or linked evidence path {value!r}")
    return resolved


def fixture_paths() -> set[str]:
    for path in PASS_ROOT.rglob("*"):
        if path.is_symlink():
            fail(f"linked fixture {path}")
    return {str(p.relative_to(ROOT)) for p in PASS_ROOT.rglob("*.py") if p.is_file()}


def capability_sites() -> dict[str, list[int]]:
    text = COMPILER.read_text()
    sites: dict[str, list[int]] = {}
    for match in re.finditer(r'unsupported\(\s*"([^"\n]+)"', text):
        sites.setdefault(match[1], []).append(text.count("\n", 0, match.start()) + 1)
    return sites


def load_registry(cases: list[dict]) -> dict:
    functional.coverage_ledger(cases)
    registry = tomllib.loads(REGISTRY.read_text())
    if set(registry) != {"schema", "features", "capabilities"} or registry["schema"] != 1:
        fail("invalid audit registry schema")
    case_by_id = {c["id"]: c for c in cases}
    expected = fixture_paths()
    mapped: set[str] = set()
    ids: set[str] = set()
    gap_ids: set[str] = set()
    for feature in registry["features"]:
        required = {"id", "owner", "contract", "checker_fixtures", "runtime_cases", "evidence_kind", "reason", "gaps"}
        if set(feature) != required or not ID.fullmatch(feature["id"]) or feature["id"] in ids:
            fail(f"invalid or duplicate feature {feature.get('id')}")
        ids.add(feature["id"])
        if type(feature["owner"]) is not int or feature["owner"] not in range(49, 70) or not feature["contract"]:
            fail(f"invalid owner/contract on {feature['id']}")
        kind = feature["evidence_kind"]
        if kind not in {"runtime", "static_only", "boundary"}:
            fail(f"unknown evidence kind on {feature['id']}")
        if kind in {"static_only", "boundary"} and not feature["reason"]:
            fail(f"missing reason on {feature['id']}")
        for field in ("checker_fixtures", "runtime_cases"):
            if not isinstance(feature[field], list) or len(set(feature[field])) != len(feature[field]):
                fail(f"duplicate or invalid {field} on {feature['id']}")
        for path in feature["checker_fixtures"]:
            if path not in expected:
                fail(f"unknown checker fixture {path}")
            local_path(path)
            mapped.add(path)
        for case in feature["runtime_cases"]:
            if case not in case_by_id:
                fail(f"unknown runtime case {case}")
        if kind == "runtime" and not feature["runtime_cases"] and not feature["gaps"]:
            fail(f"runtime claim has no evidence or finding: {feature['id']}")
        for gap in feature["gaps"]:
            if set(gap) != {"id", "owner", "kind", "reason", "reproduction"}:
                fail(f"invalid finding fields on {feature['id']}")
            if not ID.fullmatch(gap["id"]) or gap["id"] in gap_ids or type(gap["owner"]) is not int or gap["owner"] not in range(67, 70):
                fail(f"invalid finding identity/owner on {feature['id']}")
            gap_ids.add(gap["id"])
            if not gap["reason"] or gap["kind"] not in {"semantic", "evidence"}:
                fail(f"invalid finding reason/kind on {feature['id']}")
            if gap["kind"] == "semantic":
                case = case_by_id.get(gap["reproduction"])
                if case is None or case["state"] != "known_gap" or case["id"] not in feature["runtime_cases"]:
                    fail(f"semantic finding lacks registered desired/observed case: {gap['id']}")
                if case["gap"]["owner"] != f"M{gap['owner']}" or case["milestone"] != gap["owner"]:
                    fail(f"finding owner differs from case: {gap['id']}")
            else:
                local_path(gap["reproduction"])
    if mapped != expected:
        fail(f"unmapped checker fixtures: {sorted(expected - mapped)}")
    registered_gaps = {g["reproduction"] for f in registry["features"] for g in f["gaps"] if g["kind"] == "semantic"}
    if registered_gaps != {c["id"] for c in cases if c["state"] == "known_gap"}:
        fail("functional known gaps differ from audit findings")
    seen = set()
    sites = capability_sites()
    for boundary in registry["capabilities"]:
        if set(boundary) != {"feature", "classification", "owner", "reason", "tests", "runtime_cases", "probe"}:
            fail("invalid capability classification fields")
        name = boundary["feature"]
        if name not in sites or name in seen:
            fail(f"unknown or duplicate capability {name}")
        seen.add(name)
        classification = boundary["classification"]
        if classification not in {"boundary", "defensive", "context", "review", "gap"} or not boundary["reason"]:
            fail(f"unclassified capability {name}")
        if type(boundary["owner"]) is not int or boundary["owner"] not in range(49, 70):
            fail(f"invalid capability owner {name}")
        if not boundary["tests"]:
            fail(f"capability has no test/review locator: {name}")
        for path in boundary["tests"]:
            local_path(path)
        for case in boundary["runtime_cases"]:
            if case not in case_by_id:
                fail(f"capability refers to unknown case {case}")
        if classification == "boundary":
            if not any(case_by_id[c].get("capability", {}).get("feature") == name for c in boundary["runtime_cases"]):
                fail(f"boundary lacks a matching preflight control: {name}")
        if classification == "review" and boundary["owner"] < 67:
            fail(f"unresolved capability review lacks follow-up owner: {name}")
        probe = boundary["probe"]
        if not isinstance(probe, dict):
            fail(f"invalid capability probe: {name}")
        if probe:
            if set(probe) != {"path", "outcome", "code"} or probe["outcome"] not in {"analysis_error", "capability_error"}:
                fail(f"invalid capability probe: {name}")
            local_path(probe["path"])
        if classification == "defensive" and (not probe or probe["outcome"] != "analysis_error" or not re.fullmatch(r"AP[0-9]{4}", probe["code"])):
            fail(f"defensive guard lacks a structured checker rejection probe: {name}")
        if classification == "gap" and not any(case_by_id[c].get("gap", {}).get("observed", {}).get("capability", {}).get("feature") == name for c in boundary["runtime_cases"]):
            fail(f"capability gap lacks a matching observed rejection: {name}")
    if seen != set(sites):
        fail(f"unclassified compiler capabilities: {sorted(set(sites) - seen)}")
    return registry


def validate_scan(scan: dict, expected: set[str]) -> list[dict]:
    if scan.get("schema") != 1 or scan.get("complete") is not True or not isinstance(scan.get("fixtures"), list):
        fail("incomplete or unknown compiler inventory")
    rows = scan["fixtures"]
    if len(rows) != len(expected) or {row.get("path") for row in rows} != expected:
        fail("compiler inventory has missing/duplicate fixtures")
    result = []
    for row in rows:
        source = local_path(row["path"]).read_bytes().decode("utf-8")
        if row.get("source") != source:
            fail(f"compiled source changed: {row['path']}")
        if row.get("outcome") != "accepted" or row.get("stage") != "compile":
            fail(f"pass fixture drift or compiler failure: {row['path']}: {row.get('outcome')}")
        result.append({k: v for k, v in row.items() if k != "source"} | {
            "sha256": hashlib.sha256(source.encode()).hexdigest()})
    return result


def validate_probes(scan: dict, registry: dict) -> list[dict]:
    expected = {b["probe"]["path"] for b in registry["capabilities"] if b["probe"]}
    rows = scan.get("probes", [])
    if not isinstance(rows, list) or len(rows) != len(expected) or {r.get("path") for r in rows} != expected:
        fail("guard probe inventory is missing or duplicated")
    by_path = {row["path"]: row for row in rows}
    for boundary in registry["capabilities"]:
        probe = boundary["probe"]
        if not probe:
            continue
        row = by_path[probe["path"]]
        if row.get("source") != local_path(probe["path"]).read_bytes().decode("utf-8"):
            fail(f"guard probe source changed: {probe['path']}")
        if row.get("outcome") != probe["outcome"]:
            fail(f"guard probe outcome changed: {boundary['feature']}")
        if any(d.get("message", "").startswith("analysis failed before completion") for d in row.get("diagnostics", [])):
            fail(f"guard probe has an internal analysis failure: {boundary['feature']}")
        if probe["outcome"] == "analysis_error":
            if row.get("stage") != "analysis" or probe["code"] not in {d.get("code") for d in row.get("diagnostics", [])}:
                fail(f"guard probe diagnostic changed: {boundary['feature']}")
        elif row.get("stage") != "capability" or row.get("feature") != boundary["feature"]:
            fail(f"guard probe capability changed: {boundary['feature']}")
    return [{k: v for k, v in row.items() if k != "source"} | {
        "sha256": hashlib.sha256(row["source"].encode()).hexdigest()} for row in rows]


def validate_receipts(runtime: dict, oracle: dict, cases: list[dict], current: str) -> None:
    for label, report in (("runtime", runtime), ("oracle", oracle)):
        if report.get("schema") != 1 or report.get("complete") is not True or not report.get("run_id"):
            fail(f"missing/incomplete/unknown {label} receipt")
        evidence = report.get("evidence", {})
        if evidence.get("schema") != 1 or evidence.get("fingerprint") != current:
            fail(f"stale {label} compiler/input fingerprint")
        for case in cases:
            if evidence.get("case_digests", {}).get(case["id"]) != case_digest(case):
                fail(f"changed source/manifest/golden in {label}: {case['id']}")
    if oracle.get("kind") != "python_oracle" or oracle.get("python") != "3.15.0":
        fail("oracle receipt is not exact CPython 3.15.0")
    if runtime.get("parity") is not True or set(runtime.get("observations", {})) != {"host", "simulator"}:
        fail("runtime receipt lacks host/simulator parity")
    if runtime.get("coverage_missing") or runtime.get("infrastructure_error"):
        fail("runtime receipt has missing coverage/infrastructure failure")
    for case in cases:
        name = case["id"]
        expected = "KNOWN GAP" if case["state"] == "known_gap" else "PASS"
        for platform in ("host", "simulator"):
            actual = runtime["observations"][platform].get(name, {})
            if (actual.get("run_id"), actual.get("case_id"), actual.get("platform"), actual.get("milestone")) != (runtime["run_id"], name, platform, case["milestone"]):
                fail(f"wrong target/run/case identity: {name}")
            status = functional.check_observation(case, actual)[0]
            if status != expected or runtime.get("statuses", {}).get(name, {}).get(platform) != status:
                fail(f"changed/failing runtime observation: {name}")
        row = oracle.get("cases", {}).get(name, {})
        if row.get("status") != "PASS" or row.get("oracle_applicable") != (case["outcome"] in {"success", "runtime_error"}):
            fail(f"missing or wrong oracle case: {name}")


def feature_evidence(feature: dict, receipts: bool) -> str:
    if feature["gaps"]:
        return "known_gap" if any(g["kind"] == "semantic" for g in feature["gaps"]) else "missing"
    if feature["evidence_kind"] == "static_only":
        return "static_only"
    return "verified" if receipts else "missing"


def run(args: argparse.Namespace, report: dict) -> None:
    cases = functional.load_cases()
    registry = load_registry(cases)
    report["checkout"] = checkout()
    current = fingerprint()
    report["fingerprint"] = current
    report["inventory"] = {"checker_fixtures": len(fixture_paths()), "runtime_cases": len(cases),
                           "features": len(registry["features"]), "capability_families": len(registry["capabilities"])}
    if args.inventory_only:
        report["complete"] = True
        report["evidence_complete"] = False
        report["mode"] = "inventory_only"
        return
    probe_paths = sorted({b["probe"]["path"] for b in registry["capabilities"] if b["probe"]})
    args.json.parent.mkdir(parents=True, exist_ok=True)
    probe_request = args.json.parent / ("probes-" + report["run_id"] + ".json")
    probe_request.write_text(json.dumps([{"path": path, "source": local_path(path).read_bytes().decode("utf-8")} for path in probe_paths]))
    scanner = subprocess.run(["cargo", "run", "--locked", "-q", "-p", "applepie-capabilities", "--", str(ROOT), str(probe_request)],
                             cwd=ROOT, capture_output=True, text=True, timeout=180)
    if scanner.returncode:
        fail(f"compile scanner failed: {scanner.stderr[-2000:]} {scanner.stdout[-1000:]}")
    scan = json.loads(scanner.stdout)
    # Retain all collected stage results even when validation detects drift.
    report["fixtures"] = [{k: v for k, v in row.items() if k != "source"} for row in scan.get("fixtures", [])]
    report["probes"] = [{k: v for k, v in row.items() if k != "source"} for row in scan.get("probes", [])]
    report["fixtures"] = validate_scan(scan, fixture_paths())
    report["probes"] = validate_probes(scan, registry)
    runtime_path = args.runtime_json
    oracle_path = args.oracle_json
    if args.collect:
        folder = args.json.parent / ("evidence-" + report["run_id"])
        folder.mkdir(parents=True, exist_ok=True)
        runtime_path, oracle_path = folder / "runtime.json", folder / "oracle.json"
        through = max(c["milestone"] for c in cases)
        subprocess.run([sys.executable, str(ROOT / "scripts/functional.py"), "--through", str(through),
                        "--json", str(runtime_path)], cwd=ROOT, check=True, timeout=900)
        python = os.environ.get("APPLEPIE_PY315", "python3.15")
        subprocess.run([python, str(ROOT / "scripts/spec-check.py"), "--runtime-only", "--runtime-json", str(oracle_path)],
                       cwd=ROOT, check=True, timeout=600)
    receipts = runtime_path is not None and oracle_path is not None
    if receipts:
        runtime, oracle = json.loads(runtime_path.read_text()), json.loads(oracle_path.read_text())
        validate_receipts(runtime, oracle, cases, current)
        report["receipts"] = {"runtime": str(runtime_path), "oracle": str(oracle_path),
                              "runtime_run": runtime["run_id"], "oracle_run": oracle["run_id"]}
    elif runtime_path is not None or oracle_path is not None:
        fail("both runtime and oracle receipts are required")
    report["features"] = [feature | {"evidence": feature_evidence(feature, receipts)} for feature in registry["features"]]
    report["capabilities"] = [boundary | {"lines": capability_sites()[boundary["feature"]]}
                              for boundary in registry["capabilities"]]
    report["evidence_complete"] = receipts
    report["complete"] = True
    if fingerprint() != current:
        fail("compiler or input files changed during audit")
    selected = [f for f in report["features"] if f["owner"] <= args.through]
    unresolved = [f["id"] for f in selected if f["evidence"] not in {"verified", "static_only", "boundary"}]
    unresolved.extend(b["feature"] for b in registry["capabilities"]
                      if b["owner"] <= args.through and b["classification"] in {"review", "gap"})
    report["closure_missing"] = unresolved
    report["closure_passed"] = receipts and not unresolved
    if args.strict and not report["closure_passed"]:
        fail(f"strict closure through M{args.through} incomplete: {unresolved or ['host/simulator/oracle evidence']}")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--through", type=int, choices=range(66, 70), default=66)
    parser.add_argument("--json", type=Path, default=ROOT / "target/interpreter-audit/latest.json")
    parser.add_argument("--runtime-json", type=Path)
    parser.add_argument("--oracle-json", type=Path)
    parser.add_argument("--collect", action="store_true")
    parser.add_argument("--strict", action="store_true")
    parser.add_argument("--inventory-only", action="store_true")
    args = parser.parse_args()
    if args.inventory_only and (args.strict or args.collect or args.runtime_json or args.oracle_json):
        parser.error("inventory-only cannot assert closure or collect execution evidence")
    if args.collect and (args.runtime_json or args.oracle_json):
        parser.error("choose collection or existing receipts")
    report = {"schema": 1, "run_id": uuid.uuid4().hex, "through": args.through,
              "complete": False, "closure_passed": False}
    error = None
    try:
        run(args, report)
    except (ValueError, OSError, KeyError, TypeError, subprocess.SubprocessError) as exc:
        error = str(exc)
        report["complete"] = False
        report["error"] = error
    args.json.parent.mkdir(parents=True, exist_ok=True)
    args.json.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(f"audit report: {args.json}")
    print(f"inventory: {report.get('inventory', {})}; closure through M{args.through}: {report['closure_passed']}")
    if report.get("features"):
        print("evidence:", dict(Counter(f["evidence"] for f in report["features"])))
    if error:
        print(f"interpreter-audit: {error}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
