#!/usr/bin/env python3
"""Validate and report ApplePie's pinned typing conformance audit."""

from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib

from typing_audit_lib import load_simple_toml


ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "conformance" / "typing-spec.toml"
CASES = ROOT / "conformance" / "cases"
EVIDENCE_CATALOGUE = ROOT / "spec" / "evidence.toml"
RULE_CATALOGUE = ROOT / "spec" / "rules"
PINNED_COMMIT = "44f42629df028aebb783917a393172e4234ad2e7"
VALID_EXPECTATIONS = {"accept", "error", "tagged_error", "optional_error"}
VALID_OUTCOMES = {"covered", "gap", "optional"}
CAPABILITY_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
DIAGNOSTIC_RE = re.compile(r"^AP\d{4}$")
ERROR_RE = re.compile(r"#\s*E(?:(\?)|\[([^\]]+)\])?(?::|\s|$)")
EVIDENCE_ID_RE = re.compile(r"^[a-z][a-z0-9]*(?:[.-][a-z0-9]+)*$")
TEST_TARGETS = {
    "features": ROOT / "crates/applepie-checker/tests/features.rs",
    "conformance_evidence": ROOT / "crates/applepie-checker/tests/conformance_evidence.rs",
    "project": ROOT / "crates/applepie-checker/tests/project.rs",
}

RULE_ID_RE = re.compile(r"^AP-RULE-[A-Z0-9-]+$")
RULELESS_SECTIONS = {"meta", "glossary"}


class AuditError(Exception):
    pass


def load_toml(path: Path) -> dict[str, object]:
    try:
        return load_simple_toml(path)
    except (OSError, SyntaxError, ValueError) as error:
        raise AuditError(f"cannot read {path.relative_to(ROOT)}: {error}") from error


def load_evidence_registry() -> dict[str, dict[str, object]]:
    try:
        with EVIDENCE_CATALOGUE.open("rb") as source:
            data = tomllib.load(source)
    except (OSError, tomllib.TOMLDecodeError) as error:
        raise AuditError(f"cannot read spec/evidence.toml: {error}") from error
    cases = data.get("cases", [])
    artifacts = data.get("artifacts")
    if not isinstance(artifacts, list) or not artifacts:
        raise AuditError("spec/evidence.toml must contain [[artifacts]] entries")
    registry: dict[str, dict[str, object]] = {}
    python_paths: set[str] = set()
    errors: list[str] = []
    for case in cases if isinstance(cases, list) else []:
        case_id = case.get("id")
        path_name = case.get("path")
        if not isinstance(case_id, str) or not EVIDENCE_ID_RE.fullmatch(case_id):
            errors.append(f"invalid rule evidence case id: {case_id!r}")
            continue
        if case_id in registry:
            errors.append(f"duplicate evidence id: {case_id}")
            continue
        if not isinstance(path_name, str) or not (ROOT / path_name).is_file():
            errors.append(f"{case_id}: rule evidence path is missing")
            continue
        python_paths.add(path_name)
        registry[case_id] = {
            "id": case_id,
            "path": path_name,
            "kind": "catalogue-case",
        }
    for artifact in artifacts:
        artifact_id = artifact.get("id")
        path_name = artifact.get("path")
        if not isinstance(artifact_id, str) or not EVIDENCE_ID_RE.fullmatch(artifact_id):
            errors.append(f"invalid evidence artifact id: {artifact_id!r}")
            continue
        if artifact_id in registry:
            errors.append(f"duplicate evidence id: {artifact_id}")
            continue
        if not isinstance(path_name, str):
            errors.append(f"{artifact_id}: path must be a string")
            continue
        path = (ROOT / path_name).resolve()
        if not path.is_relative_to(ROOT) or not path.is_file():
            errors.append(f"{artifact_id}: evidence path is missing or outside the repository")
            continue
        kind = artifact.get("kind")
        if kind == "python-case":
            if path_name in python_paths:
                errors.append(f"Python evidence is registered more than once: {path_name}")
            python_paths.add(path_name)
            headers = [
                line.strip().removeprefix("# expect:").strip()
                for line in path.read_text().splitlines()
                if line.strip().startswith("# expect:")
            ]
            if headers != [artifact.get("expect")]:
                errors.append(f"{artifact_id}: stale or ambiguous # expect: assertion")
            target = artifact.get("test_target")
            test_name = artifact.get("test_name")
            test_path = TEST_TARGETS.get(target)
            if test_path is None or not isinstance(test_name, str):
                errors.append(f"{artifact_id}: invalid Cargo test identity")
            elif len(re.findall(rf"\bfn\s+{re.escape(test_name)}\s*\(", test_path.read_text())) != 1:
                errors.append(f"{artifact_id}: unresolved Cargo test identity")
        elif kind == "document-anchor":
            anchor = artifact.get("anchor")
            if not isinstance(anchor, str) or path.read_text().count(anchor) != 1:
                errors.append(f"{artifact_id}: unresolved document anchor")
        elif kind == "rust-test":
            target = artifact.get("test_target")
            test_name = artifact.get("test_name")
            test_path = TEST_TARGETS.get(target)
            if test_path != path or not isinstance(test_name, str):
                errors.append(f"{artifact_id}: invalid Rust test identity")
            elif len(re.findall(rf"\bfn\s+{re.escape(test_name)}\s*\(", path.read_text())) != 1:
                errors.append(f"{artifact_id}: unresolved Rust test identity")
        else:
            errors.append(f"{artifact_id}: invalid evidence kind {kind!r}")
        registry[artifact_id] = artifact
    if errors:
        raise AuditError("\n".join(errors))
    return registry


def load_rule_registry() -> set[str]:
    rule_ids: list[str] = []
    for path in sorted(RULE_CATALOGUE.glob("*.toml")):
        try:
            with path.open("rb") as source:
                data = tomllib.load(source)
        except (OSError, tomllib.TOMLDecodeError) as error:
            raise AuditError(
                f"cannot read {path.relative_to(ROOT)}: {error}"
            ) from error
        for rule in data.get("rules", []):
            rule_id = rule.get("id") if isinstance(rule, dict) else None
            if not isinstance(rule_id, str) or not RULE_ID_RE.fullmatch(rule_id):
                raise AuditError(
                    f"{path.relative_to(ROOT)} contains invalid rule id {rule_id!r}"
                )
            rule_ids.append(rule_id)
    if len(set(rule_ids)) != len(rule_ids):
        raise AuditError("spec/rules contains duplicate rule ids")
    return set(rule_ids)


def validate_section_rule_ids(
    sections: object, rule_registry: set[str]
) -> list[str]:
    errors: list[str] = []
    for entry in sections if isinstance(sections, list) else []:
        owner = entry.get("id", "<unknown>") if isinstance(entry, dict) else "<unknown>"
        rule_ids = entry.get("rule_ids") if isinstance(entry, dict) else None
        expected_empty = owner in RULELESS_SECTIONS
        if not isinstance(rule_ids, list) or (not rule_ids and not expected_empty):
            errors.append(f"section {owner}: must name catalogue rule_ids")
            continue
        if rule_ids and expected_empty:
            errors.append(f"section {owner}: must not name language rule_ids")
            continue
        seen_rule_ids: set[str] = set()
        for rule_id in rule_ids:
            if rule_id in seen_rule_ids:
                errors.append(
                    f"section {owner}: duplicate catalogue rule ID {rule_id!r}"
                )
            elif rule_id not in rule_registry:
                errors.append(
                    f"section {owner}: unresolved catalogue rule ID {rule_id!r}"
                )
            seen_rule_ids.add(rule_id)
    return errors


def expectation_for_line(line: str) -> tuple[str, str | None, str | None]:
    match = ERROR_RE.search(line)
    if not match:
        return "accept", None, None
    if match.group(1):
        return "optional_error", None, None
    tag = match.group(2)
    if tag is None:
        return "error", None, None
    if tag.endswith("+"):
        return "tagged_error", tag[:-1], "one_or_more"
    return "tagged_error", tag, "one"


def derived_status(case_map: dict[str, object]) -> str:
    mandatory = [case for case in case_map["cases"] if case["outcome"] != "optional"]
    covered = sum(case["outcome"] == "covered" for case in mandatory)
    if covered == len(mandatory):
        return "Pass"
    if covered:
        return "Partial"
    return "Unsupported"


def validate_case_map(
    path: Path,
    expected_file: str,
    upstream_root: Path | None,
    evidence_registry: dict[str, dict[str, object]],
) -> tuple[dict[str, object], list[str]]:
    data = load_toml(path)
    errors: list[str] = []
    label = path.relative_to(ROOT).as_posix()

    def complain(message: str) -> None:
        errors.append(f"{label}: {message}")

    if data.get("schema") != 1:
        complain("schema must be 1")
    if data.get("file") != expected_file:
        complain(f"file must be {expected_file!r}")
    if data.get("upstream_commit") != PINNED_COMMIT:
        complain("upstream_commit does not match the pinned revision")
    source_hash = data.get("source_sha256")
    if not isinstance(source_hash, str) or not re.fullmatch(r"[0-9a-f]{64}", source_hash):
        complain("source_sha256 must be a lowercase SHA-256 digest")
    source_lines = data.get("source_lines")
    if not isinstance(source_lines, int) or source_lines < 1:
        complain("source_lines must be a positive integer")
        source_lines = 0

    cases = data.get("cases")
    if not isinstance(cases, list) or not cases:
        complain("at least one [[cases]] entry is required")
        return data, errors

    ids: set[str] = set()
    covered_lines: set[int] = set()
    tags: defaultdict[str, list[dict[str, object]]] = defaultdict(list)
    for index, case in enumerate(cases, start=1):
        prefix = f"case {index}"
        if not isinstance(case, dict):
            complain(f"{prefix} must be a table")
            continue
        case_id = case.get("id")
        if not isinstance(case_id, str) or not CAPABILITY_RE.fullmatch(case_id):
            complain(f"{prefix} has invalid id {case_id!r}")
        elif case_id in ids:
            complain(f"duplicate case id {case_id!r}")
        else:
            ids.add(case_id)
        start, end = case.get("line_start"), case.get("line_end")
        if not isinstance(start, int) or not isinstance(end, int) or start < 1 or end < start:
            complain(f"{prefix} has invalid line range")
            continue
        if end > source_lines:
            complain(f"{prefix} ends after source_lines")
        for line_number in range(start, end + 1):
            if line_number in covered_lines:
                complain(f"line {line_number} belongs to more than one case")
            covered_lines.add(line_number)
        expectation = case.get("expectation")
        outcome = case.get("outcome")
        capability = case.get("capability")
        if expectation not in VALID_EXPECTATIONS:
            complain(f"{prefix} has invalid expectation {expectation!r}")
        if outcome not in VALID_OUTCOMES:
            complain(f"{prefix} has invalid outcome {outcome!r}")
        if expectation == "optional_error" and outcome != "optional":
            complain(f"{prefix} optional_error must have optional outcome")
        if expectation != "optional_error" and outcome == "optional":
            complain(f"{prefix} optional outcome requires optional_error")
        if not isinstance(capability, str) or not CAPABILITY_RE.fullmatch(capability):
            complain(f"{prefix} has invalid capability {capability!r}")
        if "evidence" in case:
            complain(f"{prefix} uses legacy path-only evidence")
        evidence = case.get("evidence_cases", [])
        if outcome in {"covered", "gap"} and (not isinstance(evidence, list) or not evidence):
            complain(f"{prefix} {outcome} outcome requires evidence_cases")
        resolved = []
        for item in evidence if isinstance(evidence, list) else []:
            if not isinstance(item, str) or not item:
                complain(f"{prefix} contains an invalid evidence-case ID")
            elif item not in evidence_registry:
                complain(f"{prefix} has unresolved evidence-case ID: {item}")
            else:
                resolved.append(evidence_registry[item])
        if outcome == "covered" and isinstance(evidence, list):
            runnable = [item for item in resolved if item.get("kind") == "python-case"]
            if not runnable:
                complain(f"{prefix} covered outcome requires runnable Python evidence")
            for item in runnable:
                path_name = item["path"]
                if not path_name.startswith("conformance/evidence/"):
                    complain(
                        f"{prefix} covered evidence must live under conformance/evidence: {path_name}"
                    )
        if outcome == "gap":
            reason = case.get("reason")
            diagnostic = case.get("diagnostic")
            if not isinstance(reason, str) or not reason.strip():
                complain(f"{prefix} gap requires a reason")
            if not isinstance(diagnostic, str) or not DIAGNOSTIC_RE.fullmatch(diagnostic):
                complain(f"{prefix} gap requires an APxxxx diagnostic")
        if expectation == "tagged_error":
            tag = case.get("tag")
            tag_mode = case.get("tag_mode")
            if not isinstance(tag, str) or not tag:
                complain(f"{prefix} tagged_error requires tag")
            elif tag_mode not in {"one", "one_or_more"}:
                complain(f"{prefix} tagged_error requires a valid tag_mode")
            else:
                tags[tag].append(case)

    expected_lines = set(range(1, source_lines + 1))
    missing = sorted(expected_lines - covered_lines)
    if missing:
        complain(f"unmapped source lines: {missing[:8]}{'...' if len(missing) > 8 else ''}")

    for tag, tagged_cases in tags.items():
        modes = {case["tag_mode"] for case in tagged_cases}
        if len(modes) != 1:
            complain(f"tag {tag!r} mixes tag modes")
        occurrences = sum(case["line_end"] - case["line_start"] + 1 for case in tagged_cases)
        if occurrences < 2:
            complain(f"tag {tag!r} must map at least two candidate lines")

    if upstream_root is not None:
        source_path = upstream_root / "conformance" / "tests" / expected_file
        if not source_path.is_file():
            complain(f"pinned source is missing: {source_path}")
        else:
            raw = source_path.read_bytes()
            lines = raw.decode("utf-8").splitlines()
            if hashlib.sha256(raw).hexdigest() != source_hash:
                complain("source_sha256 is stale")
            if len(lines) != source_lines:
                complain("source_lines is stale")
            for case in cases:
                if not isinstance(case, dict):
                    continue
                start, end = case.get("line_start"), case.get("line_end")
                if not isinstance(start, int) or not isinstance(end, int) or end > len(lines):
                    continue
                expected = case.get("expectation")
                tag = case.get("tag")
                tag_mode = case.get("tag_mode")
                for line_number in range(start, end + 1):
                    actual, actual_tag, actual_mode = expectation_for_line(lines[line_number - 1])
                    if actual != expected:
                        complain(
                            f"line {line_number} marker is {actual}, mapped as {expected}"
                        )
                    if actual == "tagged_error" and (actual_tag, actual_mode) != (tag, tag_mode):
                        complain(f"line {line_number} tagged marker metadata is stale")
    return data, errors


def load_audit(upstream_root: Path | None = None) -> tuple[dict[str, object], dict[str, dict[str, object]]]:
    ledger = load_toml(LEDGER)
    evidence_registry = load_evidence_registry()
    rule_registry = load_rule_registry()
    tests = ledger.get("tests")
    if not isinstance(tests, list):
        raise AuditError("typing-spec.toml must contain [[tests]] entries")
    maps: dict[str, dict[str, object]] = {}
    errors = validate_section_rule_ids(ledger.get("sections"), rule_registry)
    expected_paths: set[Path] = set()
    for group in ("sections", "tests"):
        for entry in ledger.get(group, []):
            owner = entry.get("id", entry.get("name", "<unknown>"))
            if "evidence" in entry:
                errors.append(f"{group[:-1]} {owner}: uses legacy path-only evidence")
            evidence_cases = entry.get("evidence_cases")
            if not isinstance(evidence_cases, list) or not evidence_cases:
                errors.append(f"{group[:-1]} {owner}: must name evidence_cases")
                continue
            for evidence_id in evidence_cases:
                if evidence_id not in evidence_registry:
                    errors.append(
                        f"{group[:-1]} {owner}: unresolved evidence-case ID {evidence_id!r}"
                    )
    for entry in tests:
        name = entry.get("name")
        case_map_name = entry.get("case_map")
        if not isinstance(name, str) or not isinstance(case_map_name, str):
            errors.append(f"ledger entry {name!r} must name case_map")
            continue
        path = ROOT / case_map_name
        expected_paths.add(path.resolve())
        if not path.is_file():
            errors.append(f"{name}: missing case map {case_map_name}")
            continue
        case_map, map_errors = validate_case_map(path, name, upstream_root, evidence_registry)
        errors.extend(map_errors)
        maps[name] = case_map
        actual = derived_status(case_map)
        if entry.get("result") != actual:
            errors.append(
                f"{name}: ledger result {entry.get('result')!r} does not match derived {actual!r}"
            )
    if CASES.is_dir():
        extras = sorted(
            path.relative_to(ROOT).as_posix()
            for path in CASES.glob("*.toml")
            if path.resolve() not in expected_paths
        )
        if extras:
            errors.append(f"unreferenced case maps: {', '.join(extras)}")
    if errors:
        raise AuditError("\n".join(errors))
    return ledger, maps


def run_evidence() -> None:
    command = [
        "cargo",
        "test",
        "-q",
        "-p",
        "applepie-checker",
        "--test",
        "features",
        "--test",
        "checker",
        "--test",
        "project",
        "--test",
        "conformance_evidence",
    ]
    result = subprocess.run(command, cwd=ROOT)
    if result.returncode:
        raise AuditError("adapted conformance evidence failed")


def family(name: str) -> str:
    return name.split("_", 1)[0]


def render_summary(maps: dict[str, dict[str, object]]) -> str:
    statuses = {name: derived_status(case_map) for name, case_map in maps.items()}
    totals = Counter(statuses.values())
    lines = [
        f"ApplePie typing conformance — {PINNED_COMMIT[:8]} ({len(maps)} files)",
        f"Pass {totals['Pass']}  Partial {totals['Partial']}  Unsupported {totals['Unsupported']}",
        "",
        "Families",
    ]
    families: defaultdict[str, Counter[str]] = defaultdict(Counter)
    for name, status in statuses.items():
        families[family(name)][status] += 1
    for name in sorted(families):
        counts = families[name]
        lines.append(
            f"  {name:<16} Pass {counts['Pass']:>3}  Partial {counts['Partial']:>3}  Unsupported {counts['Unsupported']:>3}"
        )

    blockers: defaultdict[str, dict[str, object]] = defaultdict(
        lambda: {"files": set(), "cases": 0}
    )
    for name, case_map in maps.items():
        for case in case_map["cases"]:
            if case["outcome"] == "gap":
                item = blockers[case["capability"]]
                item["files"].add(name)
                item["cases"] += 1
    ranked = sorted(
        blockers.items(),
        key=lambda item: (-len(item[1]["files"]), -item[1]["cases"], item[0]),
    )
    lines.extend(["", "Blocked capabilities"])
    for capability, item in ranked:
        lines.append(
            f"  {capability:<36} files {len(item['files']):>3}  cases {item['cases']:>4}"
        )
    return "\n".join(lines)


def render_file(name: str, case_map: dict[str, object]) -> str:
    lines = [
        f"{name}: {derived_status(case_map)}",
        f"source {case_map['source_sha256']} ({case_map['source_lines']} lines)",
    ]
    for case in case_map["cases"]:
        span = f"{case['line_start']}-{case['line_end']}"
        detail = f"{case['expectation']} / {case['outcome']}"
        if case["outcome"] == "gap":
            detail += f" / {case['diagnostic']} / {case['reason']}"
        lines.append(f"  {case['id']:<28} lines {span:<9} {detail}")
    return "\n".join(lines)


def self_test() -> None:
    assert expectation_for_line("x = 1") == ("accept", None, None)
    assert expectation_for_line("x = ''  # E") == ("error", None, None)
    assert expectation_for_line("x = ''  # E?") == ("optional_error", None, None)
    assert expectation_for_line("x = ''  # E[pair]") == ("tagged_error", "pair", "one")
    assert expectation_for_line("x = ''  # E[pair+]") == (
        "tagged_error",
        "pair",
        "one_or_more",
    )
    base = {
        "cases": [
            {"outcome": "covered"},
            {"outcome": "covered"},
            {"outcome": "optional"},
        ]
    }
    assert derived_status(base) == "Pass"
    base["cases"][1]["outcome"] = "gap"
    assert derived_status(base) == "Partial"
    base["cases"][0]["outcome"] = "gap"
    assert derived_status(base) == "Unsupported"

    sample_rule = "AP-RULE-SAMPLE-001"
    valid_sections = [
        {"id": "type-system", "rule_ids": [sample_rule]},
        {"id": "meta", "rule_ids": []},
        {"id": "glossary", "rule_ids": []},
    ]
    assert not validate_section_rule_ids(valid_sections, {sample_rule})
    assert any(
        "must name catalogue rule_ids" in error
        for error in validate_section_rule_ids(
            [{"id": "type-system", "rule_ids": []}], {sample_rule}
        )
    )
    assert any(
        "unresolved catalogue rule ID" in error
        for error in validate_section_rule_ids(
            [{"id": "type-system", "rule_ids": ["AP-RULE-MISSING-001"]}],
            {sample_rule},
        )
    )
    assert any(
        "duplicate catalogue rule ID" in error
        for error in validate_section_rule_ids(
            [{"id": "type-system", "rule_ids": [sample_rule, sample_rule]}],
            {sample_rule},
        )
    )
    assert any(
        "must not name language rule_ids" in error
        for error in validate_section_rule_ids(
            [{"id": "meta", "rule_ids": [sample_rule]}], {sample_rule}
        )
    )

    test_root = ROOT / "target" / "typing-audit-self-test"
    shutil.rmtree(test_root, ignore_errors=True)
    test_root.mkdir(parents=True)
    map_path = test_root / "sample.toml"
    evidence_registry = load_evidence_registry()
    valid = f'''schema = 1
file = "sample.py"
upstream_commit = "{PINNED_COMMIT}"
source_sha256 = "{'0' * 64}"
source_lines = 2

[[cases]]
id = "accepted"
line_start = 1
line_end = 1
expectation = "accept"
capability = "sample-feature"
outcome = "covered"
evidence_cases = ["conformance.aliases-explicit"]

[[cases]]
id = "blocked"
line_start = 2
line_end = 2
expectation = "error"
capability = "sample-feature"
outcome = "gap"
evidence_cases = ["conformance.aliases-explicit"]
reason = "Not implemented."
diagnostic = "AP0001"
'''

    def errors_for(source: str, upstream: Path | None = None) -> list[str]:
        map_path.write_text(source)
        _, errors = validate_case_map(
            map_path, "sample.py", upstream, evidence_registry
        )
        return errors

    assert not errors_for(valid)
    assert any("duplicate case id" in error for error in errors_for(valid.replace('id = "blocked"', 'id = "accepted"')))
    assert any("more than one case" in error for error in errors_for(valid.replace("line_start = 2", "line_start = 1")))
    assert any("unmapped source lines" in error for error in errors_for(valid.replace("line_end = 1", "line_end = 0", 1)))
    assert any("invalid capability" in error for error in errors_for(valid.replace("sample-feature", "Bad Feature", 1)))
    assert any(
        "gap outcome requires evidence_cases" in error
        for error in errors_for(
            valid.replace(
                'outcome = "gap"\nevidence_cases = ["conformance.aliases-explicit"]',
                'outcome = "gap"\nevidence_cases = []',
                1,
            )
        )
    )
    assert any(
        "unresolved evidence-case ID" in error
        for error in errors_for(
            valid.replace(
                'evidence_cases = ["conformance.aliases-explicit"]',
                'evidence_cases = ["conformance.missing"]',
                1,
            )
        )
    )

    upstream = test_root / "upstream"
    upstream_source = upstream / "conformance" / "tests" / "sample.py"
    upstream_source.parent.mkdir(parents=True)
    upstream_source.write_text("value = 1\nvalue = ''  # E\n")
    assert any("source_sha256 is stale" in error for error in errors_for(valid, upstream))

    sample_maps = {
        "alpha_one.py": {
            "source_sha256": "0" * 64,
            "source_lines": 1,
            "cases": [{"id": "one", "line_start": 1, "line_end": 1, "expectation": "accept", "capability": "zeta", "outcome": "gap", "diagnostic": "AP0001", "reason": "gap", "evidence": ["x"]}],
        },
        "beta_one.py": {
            "source_sha256": "0" * 64,
            "source_lines": 1,
            "cases": [{"id": "one", "line_start": 1, "line_end": 1, "expectation": "accept", "capability": "alpha", "outcome": "covered", "evidence": ["x"]}],
        },
    }
    summary = render_summary(sample_maps)
    assert "Pass 1  Partial 0  Unsupported 1" in summary
    assert summary.index("alpha") < summary.index("zeta")
    assert render_file("beta_one.py", sample_maps["beta_one.py"]).startswith("beta_one.py: Pass")
    shutil.rmtree(test_root)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("file", nargs="?")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--no-verify", action="store_true")
    parser.add_argument("--upstream", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    try:
        if args.self_test:
            self_test()
        if not args.no_verify and not args.check:
            run_evidence()
        _, maps = load_audit(args.upstream)
        if args.check:
            return 0
        if args.file:
            name = Path(args.file).name
            if name not in maps:
                raise AuditError(f"unknown conformance file: {args.file}")
            print(render_file(name, maps[name]))
        else:
            print(render_summary(maps))
        return 0
    except AuditError as error:
        print(f"typing-report: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
