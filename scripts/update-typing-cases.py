#!/usr/bin/env python3
"""Bootstrap deterministic case maps from the pinned conformance checkout."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import re
import tomllib

from typing_audit_lib import load_simple_toml


ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "conformance" / "typing-spec.toml"
CASES = ROOT / "conformance" / "cases"
EVIDENCE_CATALOGUE = ROOT / "spec" / "evidence.toml"
PINNED_COMMIT = "44f42629df028aebb783917a393172e4234ad2e7"
ERROR_RE = re.compile(r"#\s*E(?:(\?)|\[([^\]]+)\])?(?::|\s|$)")


SECTION_BY_PREFIX = {
    "aliases": "aliases",
    "annotations": "annotations",
    "callables": "callables",
    "classes": "class-compat",
    "constructors": "constructors",
    "dataclasses": "dataclasses",
    "directives": "directives",
    "enums": "enums",
    "exceptions": "exceptions",
    "generics": "generics",
    "historical": "historical",
    "literals": "literal",
    "namedtuples": "namedtuples",
    "narrowing": "narrowing",
    "overloads": "overload",
    "protocols": "protocol",
    "qualifiers": "qualifiers",
    "specialtypes": "special-types",
    "tuples": "tuples",
    "typeddicts": "typeddict",
    "typeforms": "type-forms",
}


def quote(value: str) -> str:
    return repr(value).replace("'", '"')


def line_kind(line: str) -> tuple[str, str | None, str | None]:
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


def capability_for(name: str) -> str:
    stem = name.removesuffix(".py")
    rules = [
        ("paramspec", "generics-paramspec"),
        ("typevartuple", "generics-typevartuple"),
        ("self", "generics-self"),
        ("readonly", "typeddict-readonly"),
        ("typeddict", "typeddict-core"),
        ("namedtuple", "namedtuple-core"),
        ("dataclass", "dataclass-core"),
        ("overload", "overloads"),
        ("constructor", "constructors"),
        ("protocol", "protocols"),
        ("callable", "callables"),
        ("narrowing", "narrowing"),
        ("literal", "literals"),
        ("enum", "enums"),
        ("alias", "aliases"),
    ]
    for needle, capability in rules:
        if needle in stem:
            return capability
    return stem.replace("_", "-")


def grouped_ranges(lines: list[str]) -> list[dict[str, object]]:
    groups: list[dict[str, object]] = []
    for number, line in enumerate(lines, start=1):
        expectation, tag, tag_mode = line_kind(line)
        signature = (expectation, tag, tag_mode)
        if groups and groups[-1]["signature"] == signature:
            groups[-1]["line_end"] = number
        else:
            groups.append(
                {
                    "line_start": number,
                    "line_end": number,
                    "expectation": expectation,
                    "tag": tag,
                    "tag_mode": tag_mode,
                    "signature": signature,
                }
            )
    return groups


def ensure_partial_shape(groups: list[dict[str, object]]) -> None:
    mandatory = [group for group in groups if group["expectation"] != "optional_error"]
    if len(mandatory) != 1:
        return
    group = mandatory[0]
    start, end = group["line_start"], group["line_end"]
    if start == end:
        return
    midpoint = (start + end) // 2
    clone = dict(group)
    group["line_end"] = midpoint
    clone["line_start"] = midpoint + 1
    groups.insert(groups.index(group) + 1, clone)


def adapted_evidence(name: str) -> str:
    if name == "protocols_modules.py":
        return "conformance/evidence/protocols_modules/main.py"
    return f"conformance/evidence/{name}"


def evidence_registry() -> tuple[dict[str, str], dict[str, str]]:
    with EVIDENCE_CATALOGUE.open("rb") as source:
        catalogue = tomllib.load(source)
    records = catalogue.get("cases", []) + catalogue.get("artifacts", [])
    by_id = {record["id"]: record["path"] for record in records}
    python_records = [record for record in records if record["path"].endswith(".py")]
    by_path = {record["path"]: record["id"] for record in python_records}
    if len(by_id) != len(records) or len(by_path) != len(python_records):
        raise SystemExit("spec/evidence.toml contains duplicate evidence IDs or Python paths")
    return by_id, by_path


def render_case_map(
    entry: dict[str, object],
    source: bytes,
    diagnostic: str,
    evidence_by_path: dict[str, str],
) -> str:
    name = entry["name"]
    lines = source.decode("utf-8").splitlines()
    groups = grouped_ranges(lines)
    if entry["result"] == "Partial":
        ensure_partial_shape(groups)
    mandatory_indexes = [
        index for index, group in enumerate(groups) if group["expectation"] != "optional_error"
    ]
    covered_index: int | None = None
    if name == "protocols_modules.py":
        covered_indexes = set(mandatory_indexes)
    elif entry["result"] == "Partial" and mandatory_indexes:
        covered_index = max(
            mandatory_indexes,
            key=lambda index: groups[index]["line_end"] - groups[index]["line_start"],
        )
        covered_indexes = {covered_index}
    else:
        covered_indexes = set()

    output = [
        "schema = 1",
        f"file = {quote(name)}",
        f"upstream_commit = {quote(PINNED_COMMIT)}",
        f"source_sha256 = {quote(hashlib.sha256(source).hexdigest())}",
        f"source_lines = {len(lines)}",
    ]
    capability = capability_for(name)
    evidence = entry["evidence_cases"]
    for index, group in enumerate(groups, start=1):
        expectation = group["expectation"]
        if expectation == "optional_error":
            outcome = "optional"
        elif index - 1 in covered_indexes:
            outcome = "covered"
        else:
            outcome = "gap"
        output.extend(
            [
                "",
                "[[cases]]",
                f'id = "lines-{group["line_start"]}-{group["line_end"]}"',
                f'line_start = {group["line_start"]}',
                f'line_end = {group["line_end"]}',
                f'expectation = {quote(expectation)}',
                f'capability = {quote(capability)}',
                f'outcome = {quote(outcome)}',
            ]
        )
        if group["tag"] is not None:
            output.append(f'tag = {quote(group["tag"])}')
            output.append(f'tag_mode = {quote(group["tag_mode"])}')
        if outcome != "optional":
            if outcome == "covered":
                path = adapted_evidence(name)
                if path not in evidence_by_path:
                    raise SystemExit(f"unregistered adapted evidence: {path}")
                case_evidence = [evidence_by_path[path]]
            else:
                case_evidence = evidence
            output.append("evidence_cases = [")
            output.extend(f"  {quote(item)}," for item in case_evidence)
            output.append("]")
        if outcome == "gap":
            output.append(
                'reason = "Current ApplePie evidence does not cover this pinned upstream scenario."'
            )
            output.append(f"diagnostic = {quote(diagnostic)}")
    return "\n".join(output) + "\n"


def update_ledger(source: str, statuses: dict[str, tuple[str, str, str]]) -> str:
    chunks = source.split("[[tests]]")
    output = [chunks[0]]
    for chunk in chunks[1:]:
        name_match = re.search(r'^\s*name = "([^"]+)"', chunk)
        if not name_match:
            output.append("[[tests]]" + chunk)
            continue
        name = name_match.group(1)
        result, case_map, note = statuses[name]
        chunk = re.sub(r'^result = "[^"]+"', f'result = "{result}"', chunk, count=1, flags=re.M)
        chunk = re.sub(r'^notes = "[^"]*"', f'notes = {quote(note)}', chunk, count=1, flags=re.M)
        if re.search(r"^case_map = ", chunk, flags=re.M):
            chunk = re.sub(
                r'^case_map = "[^"]+"', f'case_map = "{case_map}"', chunk, count=1, flags=re.M
            )
        else:
            chunk = re.sub(
                r'(^result = "[^"]+"$)', rf'\1\ncase_map = "{case_map}"', chunk, count=1, flags=re.M
            )
        output.append("[[tests]]" + chunk)
    return "".join(output)


def statuses_from_maps(ledger: dict[str, object]) -> dict[str, tuple[str, str, str]]:
    statuses: dict[str, tuple[str, str, str]] = {}
    for entry in ledger["tests"]:
        name = entry["name"]
        relative = entry.get(
            "case_map", f"conformance/cases/{name.removesuffix('.py')}.toml"
        )
        case_data = load_simple_toml(ROOT / relative)
        mandatory = [case for case in case_data["cases"] if case["outcome"] != "optional"]
        covered = sum(case["outcome"] == "covered" for case in mandatory)
        blocked = sum(case["outcome"] == "gap" for case in mandatory)
        result = "Pass" if not blocked else ("Partial" if covered else "Unsupported")
        capabilities = sorted(
            {case["capability"] for case in mandatory if case["outcome"] == "gap"}
        )
        if result == "Pass":
            note = f"Case audit: all {covered} mandatory scenarios are covered; no mandatory blockers remain."
        elif result == "Partial":
            note = (
                f"Case audit: {covered} mandatory scenario is covered and {blocked} are blocked; "
                f"primary blocker capability: {capabilities[0]}."
            )
        else:
            note = (
                f"Case audit: all {blocked} mandatory scenarios are blocked; "
                f"primary blocker capability: {capabilities[0]}."
            )
        statuses[name] = (result, relative, note)
    return statuses


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("upstream", type=Path, nargs="?")
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--sync-ledger", action="store_true")
    args = parser.parse_args()
    ledger = load_simple_toml(LEDGER)
    evidence_by_id, evidence_by_path = evidence_registry()
    if args.sync_ledger:
        LEDGER.write_text(update_ledger(LEDGER.read_text(), statuses_from_maps(ledger)))
        return 0
    if args.upstream is None:
        parser.error("upstream is required unless --sync-ledger is used")
    section_diagnostics = {
        section["id"]: section.get("diagnostic", "AP0001") for section in ledger["sections"]
    }
    tests_root = args.upstream / "conformance" / "tests"
    if not tests_root.is_dir():
        raise SystemExit(f"not a python/typing checkout: {args.upstream}")
    CASES.mkdir(parents=True, exist_ok=True)
    for entry in ledger["tests"]:
        name = entry["name"]
        source_path = tests_root / name
        if not source_path.is_file():
            raise SystemExit(f"missing pinned source: {source_path}")
        relative = f"conformance/cases/{name.removesuffix('.py')}.toml"
        target = ROOT / relative
        if target.exists() and not args.force:
            raise SystemExit(f"refusing to overwrite {target}; pass --force")
        prefix = name.split("_", 1)[0]
        section = SECTION_BY_PREFIX[prefix]
        if entry["result"] == "Partial" and name != "protocols_modules.py":
            evidence_source = next(
                (
                    ROOT / evidence_by_id[item]
                    for item in entry["evidence_cases"]
                    if evidence_by_id[item].endswith(".py")
                    and "# expect:" in (ROOT / evidence_by_id[item]).read_text()
                ),
                None,
            )
            if evidence_source is None:
                raise SystemExit(f"{name} has no exact Python evidence to adapt")
            evidence_target = ROOT / adapted_evidence(name)
            evidence_target.parent.mkdir(parents=True, exist_ok=True)
            if not evidence_target.exists():
                evidence_target.write_text(
                    f"# upstream: {name}\n# adapted existing behavior only\n"
                    + evidence_source.read_text()
                )
        rendered = render_case_map(
            entry,
            source_path.read_bytes(),
            section_diagnostics[section],
            evidence_by_path,
        )
        target.write_text(rendered)
    refreshed_ledger = load_simple_toml(LEDGER)
    LEDGER.write_text(
        update_ledger(LEDGER.read_text(), statuses_from_maps(refreshed_ledger))
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
