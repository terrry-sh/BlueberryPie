#!/usr/bin/env python3
"""One-time, lossless M61 conversion of the 49 manifest runtime cases."""
from pathlib import Path
import hashlib
import json
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SPEC = ROOT / "spec"
MANIFEST = SPEC / "evidence.toml"
FAMILIES = {
    "values": "core_values numeric_keys",
    "expressions": "short_circuit finite_syntax",
    "assignments": "assignment_order source_order",
    "control": "loop_control nested_loops empty_and_mutated_loops",
    "functions": "functions call_order variadic_calls",
    "collections": "dict_mutation list_transforms slice_error slice_zero collection_order sets set_error empty_slice_error",
    "comprehensions": "comprehensions",
    "objects": "classes protocol_classes",
    "records": "typed_dict_kwargs named_tuple dataclass enum_values aliased_special_classes dataclass_empty_options dataclass_kw_only dataclass_field_default",
    "exceptions": "partial_output assert_success raise_error raise_cause assert_error try_except try_finally try_transfer reraise nested_cleanup",
    "contexts": "with_context with_return with_failure",
    "capabilities": "unsupported_nested unsupported_dataclass_options unsupported_dataclass_factory unsupported_replacement",
    "admission": "rejected_call",
}
M61 = set("core_values numeric_keys short_circuit finite_syntax assignment_order source_order partial_output unsupported_nested rejected_call".split())
M64 = set("assert_success raise_error raise_cause assert_error try_except try_finally try_transfer reraise nested_cleanup with_context with_return with_failure".split())
M63 = set("classes protocol_classes typed_dict_kwargs named_tuple dataclass enum_values aliased_special_classes dataclass_empty_options dataclass_kw_only dataclass_field_default unsupported_dataclass_options unsupported_dataclass_factory".split())


def quoted(value: str) -> str:
    return json.dumps(value, ensure_ascii=False)


def main() -> None:
    document = tomllib.loads(MANIFEST.read_text())
    cases = document["runtime"]
    assert len(cases) == 49
    family_by_stem = {stem: family for family, stems in FAMILIES.items() for stem in stems.split()}
    assert len(family_by_stem) == 49
    records = []
    for case in cases:
        old = ROOT / case["path"]
        stem = old.stem
        family = family_by_stem[stem]
        directory = SPEC / "runtime" / family / stem
        assert old.exists() and not directory.exists()
        directory.mkdir(parents=True)
        new = directory / "main.py"
        source_bytes = old.read_bytes()
        new.write_bytes(source_bytes)
        stdout = case.get("stdout", "")
        (directory / "stdout.txt").write_bytes(stdout.encode())
        outcome = ("analysis_error" if case.get("rejected") else
                   "capability_error" if case.get("unsupported") else
                   "runtime_error" if case.get("raises") else "success")
        milestone = 61 if stem in M61 else 64 if stem in M64 else 63 if stem in M63 else 62
        case_id = f"{family}.{stem}"
        metadata = [
            "schema = 1", f"id = {quoted(case_id)}", f"milestone = {milestone}",
            'state = "active"', 'source = "main.py"', 'stdout = "stdout.txt"',
            f"outcome = {quoted(outcome)}", f"tags = [{quoted(family)}]",
        ]
        if outcome == "runtime_error":
            metadata += ["", "[exception]", f"class = {quoted(case['raises'])}", f"line = {case['line']}"]
        elif outcome == "capability_error":
            metadata += ["", "[capability]", f"feature = {quoted(case['unsupported'])}", f"line = {case['line']}"]
        elif outcome == "analysis_error":
            metadata += ["", "[[diagnostics]]", 'code = "AP2030"', "line = 6",
                         "", "[[diagnostics]]", 'code = "AP2030"', "line = 6"]
        (directory / "case.toml").write_text("\n".join(metadata) + "\n")
        records.append({"old_path": case["path"], "id": case_id,
                        "new_path": new.relative_to(ROOT).as_posix(), "old_expectation": case})
        records[-1]["source_sha256"] = hashlib.sha256(source_bytes).hexdigest()
    (SPEC / "runtime" / "migration.json").write_text(json.dumps(records, indent=2, ensure_ascii=False) + "\n")
    start = MANIFEST.read_text().index("# Controlled, single-file checked execution cases.")
    MANIFEST.write_text(MANIFEST.read_text()[:start].rstrip() + "\n")
    for record in records:
        (ROOT / record["old_path"]).unlink()
    print(f"migrated {len(records)} runtime cases")


if __name__ == "__main__":
    main()
