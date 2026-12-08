#!/usr/bin/env python3
"""Checked interpreter functional suite: strict inventory, host and simulator."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import uuid
from interpreter_evidence import identity, fingerprint

ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "spec/runtime"
REPORTS = ROOT / "target/functional"
MAX_RESULT = 1024 * 1024
MAX_OUTPUT = 64 * 1024
ID = re.compile(r"^[a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)+$")
OUTCOMES = {"success", "runtime_error", "analysis_error", "capability_error"}
TOP = {"schema", "id", "milestone", "state", "source", "stdout", "outcome", "tags", "exception", "capability", "diagnostics", "gap", "supplements"}
MILESTONES = range(61, 70)
DEFAULT_THROUGH = 66
PLAN_FILES = ("INTERPRETER_TEST_PLAN.md", "M66.md", "M67.md")


def planned_requirements() -> set[str]:
    planned = set()
    for name in PLAN_FILES:
        text = (ROOT / name).read_text()
        markers = re.findall(r"<!-- functional-requirements: ([^>]+) -->", text)
        if len(markers) != 1:
            fail(f"{name}: expected one functional requirement marker")
        ids = markers[0].split()
        if not ids or any(not re.fullmatch(r"(?:[A-Z][0-9]{2}|I[0-9]{2}_[0-9]{2})", item) for item in ids):
            fail(f"{name}: malformed functional requirement marker")
        if len(set(ids)) != len(ids) or planned.intersection(ids):
            fail(f"{name}: duplicate functional requirement marker IDs")
        planned.update(ids)
    return planned


def coverage_ledger(cases: list[dict]) -> dict:
    ledger = tomllib.loads((CORPUS / "coverage.toml").read_text())["requirements"]
    planned = planned_requirements()
    if set(ledger) != planned:
        fail(f"coverage ledger differs from plan: missing={sorted(planned - set(ledger))}, extra={sorted(set(ledger) - planned)}")
    by_id = {c["id"]: c for c in cases}
    for key, row in ledger.items():
        if (set(row) != {"milestone", "cases", "missing"} or type(row["milestone"]) is not int
                or row["milestone"] not in MILESTONES or not isinstance(row["cases"], list)
                or not row["cases"] or len(set(row["cases"])) != len(row["cases"])
                or not isinstance(row["missing"], list) or any(not isinstance(x, str) or not x for x in row["missing"])):
            fail(f"invalid coverage row {key}")
        if any(case not in by_id for case in row["cases"]):
            fail(f"unknown runtime case in coverage row {key}")
    unassigned = set(by_id) - {case for row in ledger.values() for case in row["cases"]}
    if unassigned:
        fail(f"cases absent from coverage ledger: {sorted(unassigned)}")
    return ledger


def fail(message: str) -> None:
    raise ValueError(message)


def local_file(folder: Path, name: object, suffix: str) -> Path:
    if not isinstance(name, str) or Path(name).name != name or not name.endswith(suffix):
        fail(f"{folder}: invalid local {suffix} path {name!r}")
    path = folder / name
    if not path.is_file() or path.is_symlink():
        fail(f"{folder}: missing or linked file {name}")
    return path


def validate_observed(value: dict, owner: str) -> None:
    if not isinstance(value, dict) or value.get("outcome") not in OUTCOMES:
        fail(f"{owner}: invalid observed outcome")
    allowed = {"outcome", "stdout", "exception", "capability", "diagnostics"}
    if set(value) - allowed:
        fail(f"{owner}: unknown observed field")


def load_cases() -> list[dict]:
    cases = []
    seen = set()
    for meta in sorted(CORPUS.rglob("case.toml")):
        folder = meta.parent
        case = tomllib.loads(meta.read_text())
        if set(case) - TOP or set(case) < {"schema", "id", "milestone", "state", "source", "stdout", "outcome", "tags"}:
            fail(f"{meta}: invalid metadata fields")
        if case["schema"] != 1 or type(case["milestone"]) is not int or case["milestone"] not in MILESTONES:
            fail(f"{meta}: unsupported schema or milestone")
        name = case["id"]
        if not isinstance(name, str) or not ID.fullmatch(name) or name in seen:
            fail(f"{meta}: duplicate or invalid case ID {name!r}")
        seen.add(name)
        if case["outcome"] not in OUTCOMES or case["state"] not in {"active", "known_gap"}:
            fail(f"{name}: invalid state/outcome")
        if not isinstance(case["tags"], list) or not case["tags"] or not all(isinstance(t, str) and t for t in case["tags"]):
            fail(f"{name}: invalid tags")
        if any(s not in {"recovery", "forced_gc", "limits", "execution_input", "isolation", "project_snapshot"} for s in case.get("supplements", [])):
            fail(f"{name}: invalid supplement")
        source = local_file(folder, case["source"], ".py")
        stdout = local_file(folder, case["stdout"], ".txt")
        if source.stat().st_size > MAX_RESULT or stdout.stat().st_size > MAX_OUTPUT:
            fail(f"{name}: oversized fixture")
        case["text"] = source.read_text(encoding="utf-8")
        case["expected_stdout"] = stdout.read_text(encoding="utf-8")
        if case["outcome"] in {"analysis_error", "capability_error"} and case["expected_stdout"]:
            fail(f"{name}: preflight rejection cannot print")
        if case["outcome"] == "runtime_error":
            e = case.get("exception")
            if not isinstance(e, dict) or not {"class", "line"} <= set(e) or set(e) - {"class", "line", "column", "message", "cause", "suppress_context"}:
                fail(f"{name}: invalid exception expectation")
        elif "exception" in case:
            fail(f"{name}: unexpected exception")
        if case["outcome"] == "capability_error":
            c = case.get("capability")
            if not isinstance(c, dict) or set(c) != {"feature", "line"}:
                fail(f"{name}: invalid capability expectation")
        elif "capability" in case:
            fail(f"{name}: unexpected capability")
        if case["outcome"] == "analysis_error":
            d = case.get("diagnostics")
            if not isinstance(d, list) or not d or any(set(x) - {"code", "line", "column"} or not {"code", "line"} <= set(x) for x in d):
                fail(f"{name}: invalid diagnostics")
        elif "diagnostics" in case:
            fail(f"{name}: unexpected diagnostics")
        for expected in [case.get("exception"), case.get("capability"), *(case.get("diagnostics") or [])]:
            if expected and (type(expected["line"]) is not int or not 1 <= expected["line"] <= len(case["text"].splitlines())):
                fail(f"{name}: invalid source line")
        if case["state"] == "known_gap":
            gap = case.get("gap")
            if not isinstance(gap, dict) or not {"owner", "reason", "resolution", "observed"} <= set(gap):
                fail(f"{name}: incomplete gap record")
            validate_observed(gap["observed"], name)
            local_file(folder, gap["observed"]["stdout"], ".txt")
        elif "gap" in case:
            fail(f"{name}: active case has gap metadata")
        allowed = {"case.toml", case["source"], case["stdout"]}
        if case["state"] == "known_gap":
            allowed.add(case["gap"]["observed"]["stdout"])
        if {p.name for p in folder.iterdir() if p.is_file()} != allowed:
            fail(f"{name}: orphaned or missing case file")
        case["folder"] = folder
        cases.append(case)
    source_files = {p for p in CORPUS.rglob("*.py")}
    registered = {c["folder"] / c["source"] for c in cases}
    if not cases or source_files != registered:
        fail(f"unregistered runtime sources: {sorted(str(x) for x in source_files - registered)}")
    # The migration record is immutable evidence of the old inventory and bytes.
    migration = json.loads((CORPUS / "migration.json").read_text())
    if len(migration) != 49 or len({r["old_path"] for r in migration}) != 49:
        fail("legacy migration map lost a source")
    by_id = {c["id"]: c for c in cases}
    for record in migration:
        case = by_id.get(record["id"])
        if case is None or record["new_path"] != str((case["folder"] / case["source"]).relative_to(ROOT)):
            fail(f"lost migrated case {record['id']}")
        old = record["old_expectation"]
        if hashlib.sha256((case["folder"] / case["source"]).read_bytes()).hexdigest() != record.get("source_sha256"):
            fail(f"changed migrated source {case['id']}")
        # Former preflight rejections may become supported. Preserve every
        # historical runtime golden and all source bytes; new runtime output
        # for a promoted capability case is verified against the Python oracle.
        if "stdout" in old and old["stdout"] != case["expected_stdout"]:
            fail(f"changed migrated output {case['id']}")
    return cases


def check_observation(case: dict, actual: dict) -> tuple[str, str]:
    wanted = case["outcome"]
    def contains(got: object, expected: object) -> bool:
        return (isinstance(got, dict) and isinstance(expected, dict)
            and all(k in got and contains(got[k], v) for k, v in expected.items())) if isinstance(expected, dict) else got == expected

    def matches(outcome: str, stdout: str, details: dict) -> bool:
        if actual.get("outcome") != outcome or actual.get("stdout") != stdout:
            return False
        if actual.get("stage") != ("runtime" if outcome in {"success", "runtime_error"} else "analysis" if outcome == "analysis_error" else "capability"):
            return False
        if actual.get("vm_started") != (outcome in {"success", "runtime_error"}):
            return False
        got = actual.get("detail") or {}
        if outcome == "runtime_error":
            expected = details["exception"]
            return contains(got, expected)
        if outcome == "capability_error":
            return all(got.get(k) == v for k, v in details["capability"].items())
        if outcome == "analysis_error":
            diagnostics = got.get("diagnostics", [])
            expected = details["diagnostics"]
            return len(diagnostics) == len(expected) and all(all(d.get(k) == v for k, v in e.items()) for d, e in zip(diagnostics, expected))
        return True
    if matches(wanted, case["expected_stdout"], case):
        if any(actual.get("supplements", {}).get(s) is not True for s in case.get("supplements", [])):
            return "FAIL", f"supplement failed: {actual.get('supplements')}"
        return ("UNEXPECTED PASS" if case["state"] == "known_gap" else "PASS", "")
    if case["state"] == "known_gap":
        gap = case["gap"]["observed"]
        observed_stdout = (case["folder"] / gap["stdout"]).read_text()
        if matches(gap["outcome"], observed_stdout, gap):
            return "KNOWN GAP", case["gap"]["reason"]
        return "CHANGED GAP", f"expected {gap!r}, observed {actual!r}"
    return "FAIL", f"expected {wanted} {case['expected_stdout']!r}, observed {actual!r}"


def command(args: list[str], **kwargs) -> subprocess.CompletedProcess:
    result = subprocess.run(args, text=True, capture_output=True, **kwargs)
    if result.returncode:
        fail(f"{args!r} exited {result.returncode}: {result.stderr.strip() or result.stdout.strip()}")
    return result


def run_host(cases: list[dict], run_id: str, directory: Path) -> dict[str, dict]:
    command(["cargo", "build", "--locked", "-q", "-p", "applepie-functional", "--bin", "applepie-functional-worker"], cwd=ROOT)
    worker = ROOT / "target/debug/applepie-functional-worker"
    results = {}
    for case in cases:
        request = directory / "request.json"
        result = directory / "result.json"
        result.unlink(missing_ok=True)
        request.write_text(json.dumps({"schema": 1, "run_id": run_id, "case_id": case["id"],
            "milestone": case["milestone"], "platform": "host", "source": case["text"],
            "supplements": case.get("supplements", [])}))
        try:
            proc = subprocess.run([str(worker), str(request), str(result)], cwd=ROOT,
                stdin=subprocess.DEVNULL, capture_output=True, timeout=3)
            if proc.returncode or len(proc.stdout) > MAX_OUTPUT or len(proc.stderr) > MAX_OUTPUT:
                fail(f"{case['id']}: worker failed: {proc.stderr[:1000]!r}")
            results[case["id"]] = read_result(result, case, run_id, "host")
        except subprocess.TimeoutExpired:
            fail(f"{case['id']}: host worker timed out")
    return results


def read_result(path: Path, case: dict, run_id: str, target: str) -> dict:
    if not path.is_file() or path.stat().st_size > MAX_RESULT:
        fail(f"{case['id']}: missing or oversized {target} result")
    result = json.loads(path.read_text())
    if (result.get("schema"), result.get("run_id"), result.get("case_id"), result.get("milestone"), result.get("platform")) != (1, run_id, case["id"], case["milestone"], target):
        fail(f"{case['id']}: stale or mismatched {target} result")
    return result


def wait_for_file(path: Path, seconds: float, label: str) -> Path:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if path.is_file():
            return path
        time.sleep(min(.05, max(0, deadline - time.monotonic())))
    fail(f"{label} timeout")


def sim_env() -> dict[str, str]:
    if platform.system() != "Darwin":
        fail("iOS Simulator requires macOS")
    env = os.environ.copy()
    xcode = Path("/Applications/Xcode.app/Contents/Developer")
    if "DEVELOPER_DIR" not in env and xcode.exists():
        env["DEVELOPER_DIR"] = str(xcode)
    command(["xcrun", "--sdk", "iphonesimulator", "--show-sdk-path"], env=env)
    command(["xcrun", "simctl", "list", "devices", "available", "--json"], env=env)
    return env


def launch_app(env: dict[str, str], udid: str, bundle_id: str, run_dir: Path, case_id: str, run_id: str) -> None:
    # A very short-lived command-line app can finish and write its result before
    # simctl obtains a process handle, in which case simctl itself exits 3.
    launch = subprocess.run(["xcrun", "simctl", "launch", "--terminate-running-process", udid, bundle_id],
        env=env, text=True, capture_output=True, timeout=30)
    marker = run_dir / "started.txt"
    if launch.returncode and not marker.is_file():
        try:
            wait_for_file(marker, 2, f"{case_id}: simulator launch")
        except ValueError:
            fail(f"{case_id}: simulator launch exited {launch.returncode}: {launch.stderr.strip() or launch.stdout.strip()}")
    if wait_for_file(marker, 30, f"{case_id}: simulator launch").read_text() != run_id:
        fail(f"{case_id}: stale start marker")


def run_simulator(cases: list[dict], run_id: str, directory: Path, metadata: dict | None = None) -> dict[str, dict]:
    env = sim_env()
    devices = json.loads(command(["xcrun", "simctl", "list", "devices", "available", "--json"], env=env).stdout)["devices"]
    supplied = os.environ.get("APPLEPIE_SIMULATOR_UDID")
    all_devices = [(runtime, d) for runtime, group in devices.items() for d in group if d.get("isAvailable")]
    if supplied:
        matches = [(r, d) for r, d in all_devices if d["udid"] == supplied]
        if len(matches) != 1: fail("selected simulator is not available")
        runtime, device = matches[0]
        udid, created = supplied, False
    else:
        phones = [(r, d) for r, d in all_devices if "iPhone" in d["deviceTypeIdentifier"]]
        if not phones: fail("no available iPhone simulator runtime")
        runtime = sorted({r for r, _ in phones})[-1]
        device = min((d for r, d in phones if r == runtime), key=lambda d: d["deviceTypeIdentifier"])
        udid = command(["xcrun", "simctl", "create", f"ApplePie Functional {run_id}", device["deviceTypeIdentifier"], runtime], env=env).stdout.strip()
        created = True
    print(f"simulator runtime={runtime} type={device['deviceTypeIdentifier']} udid={udid}")
    bundle_id = f"org.applepie.functionaltests.r{run_id[:12]}"
    booted_by_us = created or device["state"] != "Booted"
    installed = False
    run_dir = None
    try:
        if booted_by_us:
            command(["xcrun", "simctl", "boot", udid], env=env)
            command(["xcrun", "simctl", "bootstatus", udid, "-b"], env=env, timeout=120)
        target = "aarch64-apple-ios-sim" if platform.machine() == "arm64" else "x86_64-apple-ios"
        rust_targets = command(["rustup", "target", "list", "--installed"]).stdout
        if target not in rust_targets.splitlines(): fail(f"missing Rust target {target}")
        xcode = command(['xcodebuild', '-version'], env=env).stdout.strip().replace(chr(10), ' ')
        print(f"target={target} Xcode={xcode}")
        if metadata is not None:
            metadata.update({"runtime": runtime, "target": target, "xcode": xcode,
                             "device_type": device["deviceTypeIdentifier"]})
        command(["cargo", "build", "--locked", "--release", "-p", "applepie-functional", "--lib", "--target", target], cwd=ROOT, env=env, timeout=600)
        build = ROOT / "tools/applepie-functional/build-ios-app.sh"
        command(["bash", str(build), target, bundle_id], cwd=ROOT, env=env, timeout=120)
        app = ROOT / "target/functional/ApplePieFunctional.app"
        command(["xcrun", "simctl", "install", udid, str(app)], env=env, timeout=120)
        installed = True
        container = Path(command(["xcrun", "simctl", "get_app_container", udid, bundle_id, "data"], env=env).stdout.strip())
        run_dir = container / "Documents" / "applepie-functional"
        run_dir.mkdir(parents=True, exist_ok=True)
        results = {}
        for case in cases:
            for leaf in ("request.json", "result.json", "started.txt"):
                (run_dir / leaf).unlink(missing_ok=True)
            (run_dir / "request.json").write_text(json.dumps({"schema": 1, "run_id": run_id,
                "case_id": case["id"], "milestone": case["milestone"], "platform": "simulator", "source": case["text"],
                "supplements": case.get("supplements", [])}))
            launch_app(env, udid, bundle_id, run_dir, case["id"], run_id)
            path = wait_for_file(run_dir / "result.json", 3, f"{case['id']}: simulator execution")
            results[case["id"]] = read_result(path, case, run_id, "simulator")
        return results
    finally:
        if installed:
            subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], env=env,
                text=True, capture_output=True)
            if run_dir is not None:
                shutil.rmtree(run_dir, ignore_errors=True)
            subprocess.run(["xcrun", "simctl", "uninstall", udid, bundle_id], env=env,
                text=True, capture_output=True)
        if booted_by_us:
            subprocess.run(["xcrun", "simctl", "shutdown", udid], env=env,
                text=True, capture_output=True)
        if created:
            subprocess.run(["xcrun", "simctl", "delete", udid], env=env,
                text=True, capture_output=True)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--platform", choices=["host", "simulator", "both"], default="both")
    parser.add_argument("--through", type=int, choices=MILESTONES, default=DEFAULT_THROUGH)
    parser.add_argument("--case")
    parser.add_argument("--json", type=Path)
    parser.add_argument("--coverage", action="store_true")
    parser.add_argument("--all", action="store_true")
    args = parser.parse_args()
    cases = load_cases()
    ledger = coverage_ledger(cases)
    selected = [c for c in cases if c["milestone"] <= args.through and (args.case is None or c["id"] == args.case)]
    if not selected: fail("selection contains no cases")
    if args.coverage:
        for key, row in ledger.items():
            if row["milestone"] <= args.through:
                gaps = [case for case in row["cases"] if next(c for c in cases if c["id"] == case)["state"] == "known_gap"]
                print(f"{key}: {len(row['cases'])} fixtures, {len(gaps)} known gaps; missing: {', '.join(row['missing']) or 'none'}")
        return
    run_id = uuid.uuid4().hex
    evidence = identity(selected)
    digest = hashlib.sha256("\n".join(f"{c['id']}:{hashlib.sha256(c['text'].encode()).hexdigest()}" for c in selected).encode()).hexdigest()
    REPORTS.mkdir(parents=True, exist_ok=True)
    report_path = args.json or REPORTS / f"{run_id}.json"
    observations = {}
    environment = {"host": {"architecture": platform.machine(), "system": platform.system()}}
    try:
        with tempfile.TemporaryDirectory(prefix="functional-", dir=REPORTS) as temp:
            folder = Path(temp)
            if args.platform in {"host", "both"}:
                observations["host"] = run_host(selected, run_id, folder)
            if args.platform in {"simulator", "both"}:
                observations["simulator"] = run_simulator(selected, run_id, folder, environment.setdefault("simulator", {}))
        if evidence["fingerprint"] != fingerprint():
            fail("execution inputs changed during functional run; evidence is stale")
    except Exception as error:
        report_path.parent.mkdir(parents=True, exist_ok=True)
        report_path.write_text(json.dumps({"schema": 1, "run_id": run_id,
            "inventory_digest": digest, "through": args.through,
            "observations": observations, "infrastructure_error": str(error)}, indent=2) + "\n")
        print(f"failed-run report: {report_path}", file=sys.stderr)
        raise
    statuses = {}
    for case in selected:
        statuses[case["id"]] = {}
        for target, results in observations.items():
            status, detail = check_observation(case, results[case["id"]])
            statuses[case["id"]][target] = status
            print(f"{case['id']} [{target}] {status} {detail}")
    parity = True
    if len(observations) == 2:
        for case in selected:
            a, b = (observations[target][case["id"]].copy() for target in ("host", "simulator"))
            a.pop("platform"); b.pop("platform")
            if a != b:
                print(f"{case['id']}: target parity mismatch")
                parity = False
    report = {"schema": 1, "complete": True, "run_id": run_id, "evidence": evidence, "environment": environment,
        "inventory_digest": digest, "through": args.through,
        "cases": {case["id"]: {"milestone": case["milestone"], "classification": case["state"],
            "expected_outcome": case["outcome"], "tags": case["tags"]} for case in selected},
        "observations": observations, "statuses": statuses, "parity": parity,
        "coverage_missing": {key: row["missing"] for key, row in ledger.items()
            if row["milestone"] <= args.through and row["missing"]}}
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(f"report: {report_path}")
    if args.all and report["coverage_missing"]:
        print(f"{len(report['coverage_missing'])} requirements still have missing variants")
    if (not parity or (args.all and report["coverage_missing"]) or
        any(status not in ({"PASS"} if args.all else {"PASS", "KNOWN GAP"})
            for row in statuses.values() for status in row.values())):
        sys.exit(1)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        print(f"functional: {error}", file=sys.stderr)
        sys.exit(1)
