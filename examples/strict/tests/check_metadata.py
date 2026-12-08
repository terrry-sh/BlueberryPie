#!/usr/bin/env python3.15
"""Validate the reference-corpus decisions and quick-start contracts."""

import tomllib
from pathlib import Path


STRICT = Path(__file__).resolve().parents[1]
REQUIRED_CANDIDATE_FIELDS = {
    "id",
    "decision",
    "usefulness",
    "conditions",
    "reason",
}
DECISIONS = {
    "implemented",
    "accepted-for-investigation",
    "deferred",
    "deliberately-excluded",
}

backlog = tomllib.loads((STRICT / "backlog.toml").read_text())["candidate"]
ids = [candidate["id"] for candidate in backlog]
if len(ids) != len(set(ids)):
    raise AssertionError("reference backlog candidate IDs must be unique")
for candidate in backlog:
    missing = REQUIRED_CANDIDATE_FIELDS - candidate.keys()
    if missing:
        raise AssertionError(f"{candidate.get('id', '<unknown>')}: missing {sorted(missing)}")
    if candidate["decision"] not in DECISIONS:
        raise AssertionError(f"{candidate['id']}: unknown decision {candidate['decision']}")
seen_decisions = {candidate["decision"] for candidate in backlog}
required_decisions = {"implemented", "deferred", "deliberately-excluded"}
if not required_decisions <= seen_decisions:
    raise AssertionError(f"backlog lacks decision classes: {sorted(required_decisions - seen_decisions)}")

blockers = tomllib.loads((STRICT / "blockers.toml").read_text())["blocker"]
feature_additions = [
    blocker for blocker in blockers if blocker["kind"] == "resolved-feature-gap"
]
if len(feature_additions) > 2:
    raise AssertionError("M43 permits at most two feature additions")

for library in ("configuration", "transitions", "transforms"):
    readme = (STRICT / library / "README.md").read_text()
    for required in ("Supported profile:", "just reference-check", "intentionally excludes"):
        if required not in readme:
            raise AssertionError(f"{library}/README.md lacks {required!r}")
    cases = tomllib.loads((STRICT / library / "cases.toml").read_text())
    if not cases.get("negative"):
        raise AssertionError(f"{library} must declare an unsafe edit")

print("reference metadata: ok")
