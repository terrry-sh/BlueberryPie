#!/usr/bin/env python3.15
"""Execute the reference libraries under CPython with explicit local paths."""

import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
for package in ("configuration", "transitions", "transforms", "transform_client"):
    sys.path.insert(0, str(ROOT / package / "src"))

from configuration.model import Config  # noqa: E402
from configuration.validate import validate  # noqa: E402
from transitions.model import Event, State  # noqa: E402
from transitions.rules import step  # noqa: E402
from transform_client.demo import lengths  # noqa: E402


valid: Config = {"host": "localhost", "port": 8080}
assert validate(valid) == {"ok": True, "host": "localhost", "port": 8080}
assert validate({"host": "localhost", "port": 0}) == {
    "ok": False,
    "message": "port out of range",
}
assert validate({"host": "", "port": 8080}) == {
    "ok": False,
    "message": "host is empty",
}
assert step(State(False), Event.START).running is True
assert step(State(True), Event.STOP).running is False
assert lengths([]) == []
assert lengths(["a", "bbb"]) == [1, 3]
print("reference behavior: ok")
