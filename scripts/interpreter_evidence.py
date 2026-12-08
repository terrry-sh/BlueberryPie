"""Content identities shared by runtime, oracle, and audit reports."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import subprocess
import re

ROOT = Path(__file__).resolve().parents[1]


def digest_records(records: list[tuple[str, bytes]]) -> str:
    # Length-framed JSON avoids ambiguous path/content concatenation.
    rows = [(name, hashlib.sha256(data).hexdigest()) for name, data in sorted(records)]
    return hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()


def fingerprint(root: Path = ROOT) -> str:
    suffixes = {".rs", ".toml", ".py", ".txt", ".json", ".swift", ".h", ".m", ".plist", ".sh", ".modulemap"}
    paths = [root / name for name in ("Cargo.toml", "Cargo.lock", "justfile")]
    for name in ("crates", "tools", "scripts", "spec", "examples/swift-embedding"):
        folder = root / name
        if folder.exists():
            paths.extend(p for p in folder.rglob("*") if p.is_file() and p.suffix in suffixes
                         and "__pycache__" not in p.parts)
    records = [(str(p.relative_to(root)), p.read_bytes()) for p in set(paths) if p.is_file()]
    # Requirement selection is executable configuration embedded in the plans;
    # prose-only closure notes do not invalidate semantic receipts.
    for name in ("INTERPRETER_TEST_PLAN.md", "M66.md", "M67.md", "M68.md", "M69.md"):
        path = root / name
        if path.is_file():
            markers = re.findall(r"<!-- functional-requirements: .*? -->", path.read_text())
            records.append((name + "#requirements", "\n".join(markers).encode()))
    return digest_records(records)


def case_digest(case: dict) -> str:
    return digest_records([(p.name, p.read_bytes()) for p in case["folder"].iterdir() if p.is_file()])


def identity(cases: list[dict]) -> dict:
    return {"schema": 1, "fingerprint": fingerprint(),
            "case_digests": {c["id"]: case_digest(c) for c in cases}}


def checkout() -> dict:
    def git(*args: str) -> str:
        result = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, timeout=10)
        return result.stdout.strip() if result.returncode == 0 else "unavailable"
    return {"revision": git("rev-parse", "HEAD"), "dirty": bool(git("status", "--porcelain"))}
