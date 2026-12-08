#!/usr/bin/env python3.15
"""Apply one anchored unsafe edit in a disposable project copy per case."""

import argparse
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]
EXAMPLES = ROOT / "examples" / "strict"


def check_case(example: str, case: dict[str, str], *, verbose: bool = False) -> None:
    with tempfile.TemporaryDirectory(prefix="applepie-reference-") as scratch:
        temporary = Path(scratch)
        for package in ("configuration", "transitions", "transforms", "transform_client"):
            shutil.copytree(EXAMPLES / package, temporary / package)
        project = case.get("project", example)
        target = temporary / project / case["file"]
        source = target.read_text()
        anchor = case["before"]
        if source.count(anchor) != 1:
            raise AssertionError(f"{example}/{case['id']}: anchor is not unique")
        target.write_text(source.replace(anchor, case["after"], 1))
        command = [
            "cargo",
            "run",
            "-q",
            "-p",
            "applepie-cli",
            "--",
            "check",
            str(temporary / project),
        ]
        result = subprocess.run(
            command, cwd=ROOT, capture_output=True, text=True, check=False, timeout=30
        )
        output = result.stdout + result.stderr
        if verbose:
            print(f"--- {example}/{case['id']} ---")
            print(output, end="")
        location = f"{target}:{case['line']}:{case['column']}: {case['diagnostic']}:"
        if result.returncode == 0 or location not in output:
            raise AssertionError(
                f"{example}/{case['id']}: expected exact {location!r} failure, got\n{output}"
            )
        target.write_text(source)
        repaired = subprocess.run(
            command, cwd=ROOT, capture_output=True, text=True, check=False, timeout=30
        )
        if repaired.returncode != 0:
            raise AssertionError(
                f"{example}/{case['id']}: supported repair did not pass\n"
                f"{repaired.stdout}{repaired.stderr}"
            )

def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--verbose", action="store_true")
    args = parser.parse_args()
    for example in ("configuration", "transitions", "transforms"):
        cases = tomllib.loads((EXAMPLES / example / "cases.toml").read_text())
        for case in cases["negative"]:
            check_case(example, case, verbose=args.verbose)
    print("reference negative edits: ok")


if __name__ == "__main__":
    main()
