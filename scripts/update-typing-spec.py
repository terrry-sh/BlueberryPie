#!/usr/bin/env python3
"""Render the manifest-owned summary blocks in TYPING_SPEC.md."""

from __future__ import annotations

import argparse
import ast
from collections import Counter
from pathlib import Path
import sys
from typing import Optional

from typing_audit_lib import load_simple_toml


ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "conformance" / "typing-spec.toml"
DOCUMENT = ROOT / "TYPING_SPEC.md"

CHAPTER_TITLES = {
    "type-system": "Type system",
    "meta": "Specification meta",
    "concepts": "Concepts",
    "annotations": "Annotations",
    "type-forms": "Type forms",
    "special-types": "Special types",
    "generics": "Generics",
    "qualifiers": "Qualifiers",
    "class-compat": "Class compatibility",
    "aliases": "Aliases",
    "literal": "Literal types",
    "protocol": "Protocols",
    "callables": "Callables",
    "constructors": "Constructors",
    "overload": "Overloads",
    "exceptions": "Exceptions",
    "dataclasses": "Dataclasses",
    "typeddict": "Typed dictionaries",
    "tuples": "Tuples",
    "namedtuples": "Named tuples",
    "enums": "Enums",
    "narrowing": "Narrowing",
    "directives": "Directives",
    "distributing": "Distributing type information",
    "historical": "Historical and deprecated features",
    "glossary": "Glossary",
}


def table_text(value: object) -> str:
    return str(value).replace("|", "\\|").replace("\n", " ")


def read_manifest() -> dict[str, object]:
    """Parse the deliberately simple ledger without a third-party TOML dependency."""
    manifest: dict[str, object] = {"sections": [], "tests": []}
    current: Optional[dict[str, object]] = None
    for raw_line in MANIFEST.read_text().splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#") or line == "[upstream]":
            continue
        if line == "[[sections]]":
            current = {}
            manifest["sections"].append(current)
            continue
        if line == "[[tests]]":
            current = {}
            manifest["tests"].append(current)
            continue
        if current is not None and "=" in line:
            key, value = line.split("=", 1)
            current[key.strip()] = ast.literal_eval(value.strip())
    return manifest


def chapter_summary(manifest: dict[str, object]) -> str:
    rows = [
        "| Specification chapter | ApplePie profile | Catalogue rules | Current boundary |",
        "|---|---|---|---|",
    ]
    for section in manifest["sections"]:
        rule_ids = section.get("rule_ids", [])
        rules = "<br>".join(f"`{rule_id}`" for rule_id in rule_ids) or "—"
        rows.append(
            f"| {CHAPTER_TITLES[section['id']]} | {section['profile']} | {rules} | "
            f"{table_text(section['notes'])} |"
        )
    return "\n".join(rows)


def conformance_summary(manifest: dict[str, object]) -> str:
    counts = Counter(test["result"] for test in manifest["tests"])
    total = sum(counts.values())
    return "\n".join(
        [
            "| Official result | Files | Interpretation |",
            "|---|---:|---|",
            f"| `Pass` | {counts['Pass']} | Complete mandatory-case coverage at the pin. |",
            f"| `Partial` | {counts['Partial']} | Adapted behavior exists, but a mandatory case or deliberate exclusion remains. |",
            f"| `Unsupported` | {counts['Unsupported']} | The file primarily exercises an excluded feature. |",
            f"| Total | {total} | Must exactly match the pinned checkout. |",
        ]
    )


def gap_summary(manifest: dict[str, object]) -> str:
    blockers: dict[str, dict[str, object]] = {}
    for test in manifest["tests"]:
        case_map = load_simple_toml(ROOT / test["case_map"])
        for case in case_map["cases"]:
            if case["outcome"] != "gap":
                continue
            item = blockers.setdefault(case["capability"], {"files": set(), "cases": 0})
            item["files"].add(test["name"])
            item["cases"] += 1
    ranked = sorted(
        blockers.items(),
        key=lambda item: (-len(item[1]["files"]), -item[1]["cases"], item[0]),
    )
    rows = [
        "| Capability gap | Blocked files | Blocked scenarios |",
        "|---|---:|---:|",
    ]
    rows.extend(
        f"| `{capability}` | {len(item['files'])} | {item['cases']} |"
        for capability, item in ranked
    )
    return "\n".join(rows)


def replace_generated(document: str, label: str, generated: str) -> str:
    begin = f"<!-- BEGIN GENERATED: {label} -->"
    end = f"<!-- END GENERATED: {label} -->"
    before, separator, rest = document.partition(begin)
    if not separator:
        raise SystemExit(f"missing marker: {begin}")
    _, separator, after = rest.partition(end)
    if not separator:
        raise SystemExit(f"missing marker: {end}")
    return f"{before}{begin}\n{generated}\n{end}{after}"


def render() -> str:
    manifest = read_manifest()
    document = DOCUMENT.read_text()
    document = replace_generated(
        document, "CHAPTER SUMMARY", chapter_summary(manifest)
    )
    document = replace_generated(
        document, "CONFORMANCE SUMMARY", conformance_summary(manifest)
    )
    return replace_generated(document, "CONFORMANCE GAPS", gap_summary(manifest))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    rendered = render()
    current = DOCUMENT.read_text()
    if args.check:
        if rendered != current:
            print("TYPING_SPEC.md summaries are stale; run `just typing-spec-doc`", file=sys.stderr)
            return 1
        return 0
    DOCUMENT.write_text(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
