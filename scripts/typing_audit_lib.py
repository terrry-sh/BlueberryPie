"""Small TOML reader for ApplePie's deliberately simple audit manifests."""

from __future__ import annotations

import ast
from pathlib import Path


def _value(lines: list[str], index: int, initial: str) -> tuple[object, int]:
    text = initial.strip()
    while text.count("[") > text.count("]"):
        index += 1
        if index >= len(lines):
            raise ValueError("unterminated array")
        text += "\n" + lines[index].strip()
    return ast.literal_eval(text), index


def load_simple_toml(path: Path) -> dict[str, object]:
    root: dict[str, object] = {}
    current = root
    lines = path.read_text().splitlines()
    index = 0
    while index < len(lines):
        line = lines[index].strip()
        if not line or line.startswith("#"):
            index += 1
            continue
        if line.startswith("[[") and line.endswith("]]" ):
            name = line[2:-2].strip()
            table: dict[str, object] = {}
            root.setdefault(name, []).append(table)
            current = table
            index += 1
            continue
        if line.startswith("[") and line.endswith("]"):
            name = line[1:-1].strip()
            table = {}
            root[name] = table
            current = table
            index += 1
            continue
        if "=" not in line:
            raise ValueError(f"line {index + 1}: expected key = value")
        key, raw = line.split("=", 1)
        value, index = _value(lines, index, raw)
        current[key.strip()] = value
        index += 1
    return root
