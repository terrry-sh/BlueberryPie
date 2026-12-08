#!/usr/bin/env python3.15
"""Validate registered language evidence with pinned CPython interpreters."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import resource
import shutil
import signal
import subprocess
import sys
import tempfile
import tomllib
from functional import load_cases
from interpreter_evidence import identity, fingerprint, checkout
import uuid


ROOT = Path(__file__).resolve().parents[1]
SPEC = ROOT / "spec"
PROFILES = {"3.15": "py315"}
EVIDENCE_ID_RE = re.compile(r"^[a-z][a-z0-9]*(?:[.-][a-z0-9]+)*$")
TEST_TARGETS = {
    "features": ROOT / "crates/applepie-checker/tests/features.rs",
    "conformance_evidence": ROOT / "crates/applepie-checker/tests/conformance_evidence.rs",
    "project": ROOT / "crates/applepie-checker/tests/project.rs",
}
COMPILE_SCRIPT = """
import json, sys
cases = json.load(sys.stdin)
for case in cases:
    try:
        compile(case['source'], case['path'], 'exec')
    except SyntaxError:
        if case['validity'] != 'invalid':
            raise
    else:
        if case['validity'] == 'invalid':
            raise AssertionError(case['path'] + ' unexpectedly compiles')
"""
SEMANTIC_BOOTSTRAP = """
import runpy, sys
sys.path.insert(0, sys.argv[1])
runpy.run_path(sys.argv[2], run_name='__main__')
"""
SEMANTIC_OUTPUT_LIMIT = 64 * 1024


def fail(message: str) -> None:
    raise SystemExit(f"spec-check: {message}")


def read_toml(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def project_path(relative: str) -> Path:
    path = (ROOT / relative).resolve()
    if not path.is_relative_to(ROOT) or not path.is_file():
        fail(f"evidence path is missing or outside the repository: {relative}")
    return path


def anchor_offset(text: str, anchor: str, occurrence: object, owner: str) -> int:
    offsets = [match.start() for match in re.finditer(re.escape(anchor), text)]
    if occurrence is None:
        if len(offsets) != 1:
            fail(f"diagnostic anchor is not unique on {owner}")
        return offsets[0]
    if not isinstance(occurrence, int) or isinstance(occurrence, bool) or occurrence < 1:
        fail(f"diagnostic anchor occurrence is invalid on {owner}")
    if occurrence > len(offsets):
        fail(f"diagnostic anchor occurrence is missing on {owner}")
    return offsets[occurrence - 1]


def python_fences(document: str) -> list[str]:
    return [
        match.group(1)
        for match in re.finditer(r"^```python\s*\n(.*?)^```\s*$", document, re.MULTILINE | re.DOTALL)
    ]


def validate_documentation_examples(case_by_id: dict[str, dict]) -> None:
    manifest = read_toml(SPEC / "documentation.toml")
    entries = manifest.get("examples", [])
    entry_by_key: dict[tuple[str, int], dict] = {}
    for entry in entries:
        document = entry.get("document")
        index = entry.get("index")
        key = (document, index)
        if (
            not isinstance(document, str)
            or not isinstance(index, int)
            or isinstance(index, bool)
            or index < 1
            or key in entry_by_key
        ):
            fail(f"invalid or duplicate documentation example identity: {key}")
        entry_by_key[key] = entry

    seen: set[tuple[str, int]] = set()
    for document in ("STATIC_ANALYSER.md", "TYPING_SPEC.md", "ACCEPTANCE.md"):
        path = project_path(document)
        for index, source in enumerate(python_fences(path.read_text()), start=1):
            key = (document, index)
            entry = entry_by_key.get(key)
            if entry is None:
                fail(f"unclassified Python documentation example: {document} #{index}")
            seen.add(key)
            classification = entry.get("classification")
            if classification == "accepted":
                case_id = entry.get("case")
                case = case_by_id.get(case_id)
                if case is None or case.get("applepie_result") != "accepted":
                    fail(f"documentation example has invalid accepted case: {key}")
                if not case["path"].startswith("spec/docs/"):
                    fail(f"documentation example fixture is outside spec/docs: {key}")
                if project_path(case["path"]).read_text() != source:
                    fail(f"documentation example fixture is stale: {key} / {case_id}")
            elif classification == "illustrative":
                if not entry.get("reason"):
                    fail(f"illustrative documentation example has no rationale: {key}")
            else:
                fail(f"invalid documentation example classification: {key}")
    extras = set(entry_by_key) - seen
    if extras:
        fail(f"documentation manifest references missing examples: {sorted(extras)!r}")


def validate_artifacts(artifacts: list[dict], cases: list[dict]) -> dict[str, dict]:
    artifact_by_id = {artifact["id"]: artifact for artifact in artifacts}
    case_ids = {case["id"] for case in cases}
    if len(artifact_by_id) != len(artifacts) or case_ids & artifact_by_id.keys():
        fail("duplicate evidence ID")
    case_paths = {case["path"] for case in cases}
    python_paths: set[str] = set()
    for artifact in artifacts:
        artifact_id = artifact["id"]
        if not EVIDENCE_ID_RE.fullmatch(artifact_id):
            fail(f"invalid evidence-artifact ID: {artifact_id}")
        path = project_path(artifact["path"])
        if artifact["path"] in case_paths:
            fail(f"evidence path is registered as both a rule case and artifact: {artifact_id}")
        kind = artifact.get("kind")
        if kind == "python-case":
            relative = path.relative_to(ROOT).as_posix()
            if relative in python_paths:
                fail(f"Python evidence is registered more than once: {relative}")
            python_paths.add(relative)
            headers = [
                line.strip().removeprefix("# expect:").strip()
                for line in path.read_text().splitlines()
                if line.strip().startswith("# expect:")
            ]
            if headers != [artifact.get("expect")]:
                fail(f"stale or ambiguous expectation on evidence artifact {artifact_id}")
            target = artifact.get("test_target")
            test_name = artifact.get("test_name")
            test_path = TEST_TARGETS.get(target)
            if test_path is None or not isinstance(test_name, str):
                fail(f"invalid test identity on evidence artifact {artifact_id}")
            declaration = re.compile(rf"\bfn\s+{re.escape(test_name)}\s*\(")
            if len(declaration.findall(test_path.read_text())) != 1:
                fail(f"unresolved test identity on evidence artifact {artifact_id}")
        elif kind == "document-anchor":
            anchor = artifact.get("anchor")
            if not isinstance(anchor, str) or path.read_text().count(anchor) != 1:
                fail(f"unresolved document anchor on evidence artifact {artifact_id}")
        elif kind == "rust-test":
            target = artifact.get("test_target")
            test_name = artifact.get("test_name")
            test_path = TEST_TARGETS.get(target)
            if test_path != path or not isinstance(test_name, str):
                fail(f"invalid Rust test identity on evidence artifact {artifact_id}")
            declaration = re.compile(rf"\bfn\s+{re.escape(test_name)}\s*\(")
            if len(declaration.findall(path.read_text())) != 1:
                fail(f"unresolved Rust test identity on evidence artifact {artifact_id}")
        else:
            fail(f"invalid evidence-artifact kind on {artifact_id}")
    return artifact_by_id


def runtime_catalogue() -> list[dict]:
    cases = []
    for case in load_cases():
        record = {"id": case["id"], "state": case["state"],
                  "path": str((case["folder"] / case["source"]).relative_to(ROOT))}
        if case["outcome"] == "analysis_error":
            record["rejected"] = True
        elif case["outcome"] == "capability_error":
            record["unsupported"] = case["capability"]["feature"]
            record["line"] = case["capability"]["line"]
        else:
            record["stdout"] = case["expected_stdout"]
            if case["outcome"] == "runtime_error":
                record["raises"] = case["exception"]["class"]
                record["line"] = case["exception"]["line"]
        if case["state"] == "known_gap":
            observed = case["gap"]["observed"]
            record["observed_outcome"] = observed["outcome"]
            record["observed_stdout"] = (case["folder"] / observed["stdout"]).read_text()
            if observed["outcome"] == "runtime_error":
                record["observed_raises"] = observed["exception"]["class"]
                record["observed_line"] = observed["exception"]["line"]
            elif observed["outcome"] == "analysis_error":
                record["observed_diagnostics"] = observed["diagnostics"]
            elif observed["outcome"] == "capability_error":
                record["observed_capability"] = observed["capability"]
        cases.append(record)
    return cases


def load_catalogue() -> tuple[list[dict], list[dict]]:
    rules = [
        rule
        for path in sorted((SPEC / "rules").glob("*.toml"))
        for rule in read_toml(path).get("rules", [])
    ]
    evidence = read_toml(SPEC / "evidence.toml")
    cases = evidence.get("cases", [])
    artifacts = evidence.get("artifacts", [])
    artifact_by_id = validate_artifacts(artifacts, cases)
    rule_by_id = {rule["id"]: rule for rule in rules}
    case_by_id = {case["id"]: case for case in cases}
    if len(rule_by_id) != len(rules) or len(case_by_id) != len(cases):
        fail("duplicate rule or evidence-case ID")
    for rule in rules:
        if not rule["description"] or rule["support"] not in {"supported", "partial", "excluded"}:
            fail(f"invalid rule description or support: {rule['id']}")
        if rule.get("planning") not in {"implemented", "active", "deferred"}:
            fail(f"invalid planning status: {rule['id']}")
        source = rule.get("source", "")
        if not any(
            source.startswith(prefix)
            for prefix in ("STATIC_ANALYSER.md#", "TYPING_SPEC.md#", "ACCEPTANCE.md#")
        ):
            fail(f"invalid normative source reference: {rule['id']}")
        if not rule.get("source_revision"):
            fail(f"missing normative source revision: {rule['id']}")
        if rule["support"] == "excluded" and not rule.get("rationale"):
            fail(f"excluded rule has no rationale: {rule['id']}")
        if not set(rule["profiles"]) <= PROFILES.keys():
            fail(f"invalid profile on rule {rule['id']}")
        interactions = rule.get("interactions", [])
        if not rule.get("accepted", []) and not rule.get("rejected", []) and not interactions:
            fail(f"rule has no evidence: {rule['id']}")
        for artifact_id in interactions:
            artifact = artifact_by_id.get(artifact_id)
            if artifact is None or artifact.get("kind") != "rust-test":
                fail(f"rule {rule['id']} has invalid interaction evidence {artifact_id}")
        for result, field in (("accepted", "accepted"), ("rejected", "rejected")):
            for case_id in rule.get(field, []):
                case = case_by_id.get(case_id)
                if case is None or case["applepie_result"] != result:
                    fail(f"rule {rule['id']} has invalid {field} evidence {case_id}")
                if rule["id"] not in case["rules"]:
                    fail(f"rule/case link is not bidirectional: {rule['id']} / {case_id}")
    for case in cases:
        analysis = case.get("analysis", "source")
        if analysis not in {"source", "project"}:
            fail(f"invalid analysis mode on case {case['id']}")
        source_paths = case.get("sources", [case["path"]])
        if (
            not isinstance(source_paths, list)
            or not source_paths
            or case["path"] not in source_paths
        ):
            fail(f"invalid source inventory on case {case['id']}")
        if analysis == "source" and source_paths != [case["path"]]:
            fail(f"standalone case declares extra sources: {case['id']}")
        sources = {name: project_path(name).read_text() for name in source_paths}
        source = sources[case["path"]]
        if not set(case["profiles"]) <= PROFILES.keys() or not case["profiles"]:
            fail(f"invalid profile on case {case['id']}")
        if case["python_validity"] not in {"valid", "invalid"}:
            fail(f"invalid Python-validity classification: {case['id']}")
        if case["applepie_result"] not in {"accepted", "rejected"}:
            fail(f"invalid ApplePie result: {case['id']}")
        state = case.get("state", "active")
        if state not in {"active", "xfail"}:
            fail(f"invalid functional case state: {case['id']}")
        if state == "xfail":
            if (
                case.get("observed_result") not in {"accepted", "rejected"}
                or not case.get("reason")
                or not case.get("observed_diagnostics")
                and case["observed_result"] == "rejected"
            ):
                fail(f"xfail lacks exact current behavior or reason: {case['id']}")
        elif any(key in case for key in ("observed_result", "observed_diagnostics", "reason")):
            fail(f"active case retains xfail metadata: {case['id']}")
        if case.get("acceptance") not in {None, "checked", "checkedWithAssumptions", "rejected"}:
            fail(f"invalid project acceptance on {case['id']}")
        if case.get("acceptance") and analysis != "project":
            fail(f"source case declares project acceptance: {case['id']}")
        assumptions = case.get("assumptions")
        if assumptions is not None:
            if analysis != "project" or not isinstance(assumptions, list):
                fail(f"invalid assumption inventory on {case['id']}")
            for assumption in assumptions:
                if (
                    assumption.get("file") not in source_paths
                    or not assumption.get("module")
                    or assumption.get("reason")
                    not in {"missingImplementation", "interfaceVerificationDisabled"}
                ):
                    fail(f"invalid project assumption on {case['id']}")
        diagnostics = case.get("diagnostics", [])
        if case["applepie_result"] == "accepted" and diagnostics:
            fail(f"accepted case declares diagnostics: {case['id']}")
        if case["applepie_result"] == "rejected" and not diagnostics:
            fail(f"rejected case has no exact diagnostic evidence: {case['id']}")
        for diagnostic in [*diagnostics, *case.get("observed_diagnostics", [])]:
            if not diagnostic["code"].startswith("AP"):
                fail(f"invalid diagnostic code on {case['id']}")
            if diagnostic["rule"] not in case["rules"]:
                fail(f"diagnostic rule is not linked to case {case['id']}")
            context = diagnostic["context"]
            spelling = diagnostic["range"]
            anchor_offset(
                source, context, diagnostic.get("context_occurrence"), case["id"]
            )
            anchor_offset(
                context, spelling, diagnostic.get("range_occurrence"), case["id"]
            )
        for expected_type in case.get("types", []):
            expected_source = sources.get(expected_type.get("file", case["path"]))
            if expected_source is None or not expected_type.get("display"):
                fail(f"invalid type expectation on {case['id']}")
            context = expected_type["context"]
            anchor_offset(
                expected_source,
                context,
                expected_type.get("context_occurrence"),
                case["id"],
            )
            anchor_offset(
                context,
                expected_type["range"],
                expected_type.get("range_occurrence"),
                case["id"],
            )
        for rule_id in case["rules"]:
            if rule_id not in rule_by_id:
                fail(f"case {case['id']} references unknown rule {rule_id}")
    validate_documentation_examples(case_by_id)
    runtime_catalogue()
    return rules, cases


def render_index(rules: list[dict], cases: list[dict]) -> str:
    lines = [
        "# ApplePie language-rule index",
        "",
        "Generated from `spec/rules/*.toml` by `just spec-doc`.",
        "Rule descriptions are reviewed in the source catalogue.",
        "",
        "| Rule | Profiles | Support | Planning | Normative source | Description |",
        "|---|---|---|---|---|---|",
    ]
    for rule in sorted(rules, key=lambda record: record["id"]):
        lines.append(
            f"| `{rule['id']}` | {', '.join(rule['profiles'])} | "
            f"{rule['support']} | {rule['planning']} | `{rule['source']}` "
            f"({rule['source_revision']}) | {rule['description']} |"
        )
    lines.extend([
        "",
        "## Functional cases",
        "",
        "The desired result is the language contract. Strict expected failures record",
        "the current checker result and fail if that result changes or begins to pass.",
        "",
        "| Case | Profiles | State | Desired result | Current limitation |",
        "|---|---|---|---|---|",
    ])
    for case in sorted(cases, key=lambda record: record["id"]):
        state = case.get("state", "active")
        reason = case.get("reason", "").replace("|", "\\|")
        lines.append(
            f"| `{case['id']}` | {', '.join(case['profiles'])} | "
            f"{state} | {case['applepie_result']} | {reason} |"
        )
    lines.extend([
        "",
        "## Checked runtime cases",
        "",
        "Controlled single-file outcomes are registered in `spec/runtime/*/*/case.toml`.",
        "`just runtime-check` compares stdout and exception class with exact CPython",
        "3.15.0 and checks ApplePie error locations. Capability and admission errors",
        "must produce no user output. The host Rust suite checks the same expectations.",
        "Registration records the required outcome; it does not certify a release gate.",
        "",
        "| Source | Checker | Execution outcome |",
        "|---|---|---|",
    ])
    for case in runtime_catalogue():
        outcome = (
            "Admission error; no output" if case.get("rejected")
            else f"Unsupported: {case['unsupported']} (line {case['line']})" if "unsupported" in case
            else f"{case['raises']} (line {case['line']}) and recorded stdout" if "raises" in case
            else "Recorded stdout"
        )
        admission = "Rejected" if case.get("rejected") else "Accepted"
        if case["state"] == "known_gap":
            outcome += f"; known gap: {case['observed_outcome']}"
        lines.append(f"| [{case['path']}]({case['path']}) | {admission} | {outcome} |")
    return "\n".join(lines) + "\n"


def interpreter(profile: str, pins: dict, selected_override: str | None = None) -> str:
    key = PROFILES[profile]
    selected = selected_override or os.environ.get(
        f"APPLEPIE_PY{profile.replace('.', '')}", f"python{profile}"
    )
    executable = shutil.which(selected)
    if executable is None:
        fail(f"required Python {profile} interpreter is missing ({selected})")
    try:
        result = subprocess.run(
            [executable, "-I", "-c", "import platform; print(platform.python_version())"],
            capture_output=True,
            text=True,
            timeout=10,
            check=True,
        )
    except (OSError, subprocess.SubprocessError) as error:
        fail(f"cannot identify Python {profile} interpreter {executable}: {error}")
    actual = result.stdout.strip()
    if actual != pins[key]:
        fail(f"Python {profile} must be exactly {pins[key]}, got {actual} at {executable}")
    print(f"Python {profile}: {actual} ({executable})")
    return executable


def verify_interpreter_failures(pins: dict) -> None:
    missing = str(ROOT / "target" / "definitely-missing-python")
    try:
        interpreter("3.15", pins, missing)
    except SystemExit as error:
        if "interpreter is missing" not in str(error):
            fail(f"missing-interpreter check produced the wrong error: {error}")
    else:
        fail("missing-interpreter check unexpectedly succeeded")

    wrong_pins = dict(pins)
    wrong_pins[PROFILES["3.15"]] = "0.0.0"
    try:
        interpreter("3.15", wrong_pins, sys.executable)
    except SystemExit as error:
        if "must be exactly 0.0.0" not in str(error):
            fail(f"wrong-interpreter check produced the wrong error: {error}")
    else:
        fail("wrong-interpreter check unexpectedly succeeded")


def run_compile_payload(executable: str, payload: list[dict]) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [executable, "-I", "-c", COMPILE_SCRIPT],
        input=json.dumps(payload),
        capture_output=True,
        text=True,
        timeout=30,
    )


def verify_compile_oracle(executable: str, profile: str) -> None:
    control = [
        {"path": "valid.py", "source": "value = 1\n", "validity": "valid"},
        {"path": "invalid.py", "source": "if\n", "validity": "invalid"},
    ]
    if run_compile_payload(executable, control).returncode:
        fail(f"Python {profile} compile-oracle controls failed")
    for broken in (
        [{"path": "broken.py", "source": "if\n", "validity": "valid"}],
        [{"path": "broken.py", "source": "value = 1\n", "validity": "invalid"}],
    ):
        if run_compile_payload(executable, broken).returncode == 0:
            fail(f"Python {profile} compile oracle accepted a broken classification")


def compile_cases(executable: str, profile: str, cases: list[dict]) -> None:
    registered = [case for case in cases if profile in case["profiles"]]
    sources = {
        str(path.relative_to(ROOT)): {
            "path": str(path.relative_to(ROOT)),
            "source": path.read_text(),
            "validity": "valid",
        }
        for path in (ROOT / "crates/applepie-checker/tests/features/pass").glob("*.py")
    }
    for case in registered:
        for path_name in case.get("sources", [case["path"]]):
            validity = case["python_validity"] if path_name == case["path"] else "valid"
            record = {
                "path": path_name,
                "source": project_path(path_name).read_text(),
                "validity": validity,
            }
            previous = sources.get(path_name)
            if previous is not None and previous != record:
                fail(f"conflicting Python validity for {path_name}")
            sources[path_name] = record
    payload = [sources[name] for name in sorted(sources)]
    result = run_compile_payload(executable, payload)
    if result.returncode:
        fail(f"Python {profile} compilation failed:\n{result.stderr[-4000:]}")
    print(f"Python {profile}: compiled {len(payload)} source cases")


def check_applepie_cases(cases: list[dict], applepie: Path) -> None:
    for case in cases:
        result = subprocess.run(
            [str(applepie), "check", case["path"]],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=30,
        )
        accepted = result.returncode == 0
        result_expected = case.get("observed_result", case["applepie_result"])
        if accepted != (result_expected == "accepted"):
            fail(f"ApplePie result changed for {case['id']}: {result.stderr[-2000:]}")


def run_functional_harness() -> None:
    subprocess.run(
        ["cargo", "test", "-p", "applepie-checker", "--test", "spec_catalogue", "--", "--nocapture"],
        cwd=ROOT,
        check=True,
    )
    subprocess.run(
        ["cargo", "test", "-q", "-p", "applepie-lsp", "--test", "reference_projects"],
        cwd=ROOT,
        check=True,
    )


def run_bounded_semantic(
    executable: str, directory: Path, entry: Path, *, suppress_syntax_warnings: bool = False
) -> tuple[int, str, str]:
    stdout_path = directory / ".stdout"
    stderr_path = directory / ".stderr"

    def limit_output() -> None:
        resource.setrlimit(
            resource.RLIMIT_FSIZE,
            (SEMANTIC_OUTPUT_LIMIT, SEMANTIC_OUTPUT_LIMIT),
        )

    with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
        process = subprocess.Popen(
            [
                executable,
                *(["-W", "ignore::SyntaxWarning"] if suppress_syntax_warnings else []),
                "-I",
                "-c",
                SEMANTIC_BOOTSTRAP,
                str(directory),
                str(entry),
            ],
            cwd=directory,
            stdin=subprocess.DEVNULL,
            stdout=stdout,
            stderr=stderr,
            start_new_session=True,
            preexec_fn=limit_output,
        )
        try:
            returncode = process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
            fail(f"semantic execution timed out: {entry.name}")
    stdout = stdout_path.read_bytes()
    stderr = stderr_path.read_bytes()
    if len(stdout) > SEMANTIC_OUTPUT_LIMIT or len(stderr) > SEMANTIC_OUTPUT_LIMIT:
        fail(f"semantic execution exceeded output limit: {entry.name}")
    return (
        returncode,
        stdout.decode("utf-8", errors="replace"),
        stderr.decode("utf-8", errors="replace"),
    )


def run_bounded_checked(applepie: Path, directory: Path, entry: Path) -> tuple[int, str, str]:
    out_path, err_path = directory / ".applepie-out", directory / ".applepie-err"
    with out_path.open("wb") as out, err_path.open("wb") as err:
        process = subprocess.Popen(
            [str(applepie), "run", str(entry)],
            cwd=directory,
            stdin=subprocess.DEVNULL,
            stdout=out,
            stderr=err,
            start_new_session=True,
            preexec_fn=lambda: resource.setrlimit(
                resource.RLIMIT_FSIZE,
                (SEMANTIC_OUTPUT_LIMIT, SEMANTIC_OUTPUT_LIMIT),
            ),
        )
        try:
            code = process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
            fail(f"checked runtime timed out: {entry}")
    if out_path.stat().st_size > SEMANTIC_OUTPUT_LIMIT or err_path.stat().st_size > SEMANTIC_OUTPUT_LIMIT:
        fail(f"checked runtime exceeded output limit: {entry}")
    return code, out_path.read_text(errors="replace"), err_path.read_text(errors="replace")


def run_semantic_cases(executable: str, profile: str, cases: list[dict], applepie: Path) -> None:
    for case in cases:
        if profile not in case["profiles"] or case["execution"] == "compile-only":
            continue
        sources = [project_path(path) for path in case.get("sources", [case["path"]])]
        controlled_roots = (SPEC / "semantic", SPEC / "cases")
        if any(
            not any(source.is_relative_to(root) for root in controlled_roots)
            for source in sources
        ):
            fail(f"executable case has a source outside the controlled corpus: {case['id']}")
        source_root = Path(os.path.commonpath([source.parent for source in sources]))
        entry_relative = project_path(case["path"]).relative_to(source_root)
        with tempfile.TemporaryDirectory(prefix="applepie-spec-") as directory:
            snapshot = Path(directory)
            for source in sources:
                target = snapshot / source.relative_to(source_root)
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, target)
            returncode, stdout, stderr = run_bounded_semantic(
                executable, snapshot, snapshot / entry_relative
            )
            if case.get("observed_result", case["applepie_result"]) == "accepted":
                checked = run_bounded_checked(applepie, snapshot, snapshot / entry_relative)
                if checked != (returncode, stdout, stderr):
                    fail(
                        f"checked semantic case {case['id']} differs from Python: "
                        f"Python={(returncode, stdout, stderr)!r}, ApplePie={checked!r}"
                    )
        expected = case["execution"]
        if expected == "success" and returncode != 0:
            fail(f"semantic case {case['id']} failed: {stderr[-2000:]}")
        if expected.startswith("raises:"):
            error = expected.split(":", 1)[1]
            if returncode == 0 or error not in stderr:
                fail(f"semantic case {case['id']} did not raise {error}")
        elif expected.startswith("stdout:"):
            output = expected.split(":", 1)[1]
            if returncode != 0 or stdout != output or stderr:
                fail(
                    f"semantic case {case['id']} output changed: "
                    f"stdout={stdout!r}, stderr={stderr[-2000:]!r}"
                )
        elif expected != "success":
            fail(f"unknown execution expectation on {case['id']}")


def build_checked_cli() -> Path:
    subprocess.run(["cargo", "build", "-q", "-p", "applepie-cli"], cwd=ROOT, check=True)
    return ROOT / "target/debug/applepie"


def run_runtime_cases(executable: str, applepie: Path, receipt: Path | None = None) -> None:
    """Compare checked single-file execution with the pinned Python oracle."""
    cases = runtime_catalogue()
    evidence = identity(load_cases())
    for case in cases:
        relative = case.get("path")
        if not isinstance(relative, str) or not relative.startswith("spec/runtime/"):
            fail(f"invalid checked runtime case path: {relative!r}")
        source = project_path(relative)
        with tempfile.TemporaryDirectory(prefix="applepie-runtime-") as directory:
            snapshot = Path(directory)
            entry = snapshot / source.name
            shutil.copyfile(source, entry)
            # Some admitted syntax (notably return in finally) intentionally
            # emits a CPython 3.15 SyntaxWarning; it is not program stderr.
            py_code, py_stdout, py_stderr = run_bounded_semantic(
                executable, snapshot, entry, suppress_syntax_warnings=True
            )
            ap_code, ap_stdout, ap_stderr = run_bounded_checked(applepie, snapshot, entry)
        unsupported = case.get("unsupported")
        if case.get("rejected"):
            if ap_code == 0 or ap_stdout or not re.search(r"\bAP\d{4}:", ap_stderr):
                fail(f"checker-rejected runtime case executed or changed: {relative}")
            continue
        if unsupported:
            if ap_code == 0 or ap_stdout or f"unsupported interpreter capability: {unsupported}" not in ap_stderr:
                fail(f"unsupported case executed or changed: {relative}: {ap_stdout!r} {ap_stderr[-1000:]!r}")
            location = f"{source.name}:{case['line']}:"
            if location not in ap_stderr:
                fail(f"unsupported case lost its source location: {relative}")
            continue
        expected_stdout = case.get("stdout")
        ap_expected_stdout = case.get("observed_stdout", expected_stdout)
        if py_stdout != expected_stdout or ap_stdout != ap_expected_stdout:
            fail(f"runtime output mismatch on {relative}: Python={py_stdout!r}, ApplePie={ap_stdout!r}")
        expected_error = case.get("raises")
        if expected_error:
            if py_code == 0:
                fail(f"runtime error absent on {relative}")
            if not re.search(rf"\b{re.escape(expected_error)}:", py_stderr):
                fail(f"Python exception changed on {relative}: {py_stderr[-1000:]}")
        elif py_code or py_stderr:
            fail(f"runtime case failed on {relative}: Python={py_stderr[-1000:]!r}")
        if case.get("observed_outcome") == "analysis_error":
            if ap_code == 0 or not case["observed_diagnostics"]:
                fail(f"ApplePie analysis gap changed on {relative}")
            for diagnostic in case["observed_diagnostics"]:
                if not re.search(rf"{re.escape(source.name)}:{diagnostic['line']}:\d+: {re.escape(diagnostic['code'])}:", ap_stderr):
                    fail(f"ApplePie analysis gap changed on {relative}: {ap_stderr[-1000:]}")
            continue
        if case.get("observed_outcome") == "capability_error":
            capability = case["observed_capability"]
            if ap_code == 0 or ap_stdout or f"unsupported interpreter capability: {capability['feature']}" not in ap_stderr:
                fail(f"ApplePie capability gap changed on {relative}")
            continue
        ap_error = case.get("observed_raises") if "observed_outcome" in case else expected_error
        if ap_error:
            if ap_code == 0:
                fail(f"ApplePie runtime error absent on {relative}")
            if not re.search(rf"\b{re.escape(ap_error)}:", ap_stderr):
                fail(f"ApplePie exception differs on {relative}: {ap_stderr[-1000:]}")
            if not re.search(rf"{re.escape(source.name)}:{case.get('observed_line') or case.get('line')}:\d+:", ap_stderr):
                fail(f"ApplePie exception lost source location: {relative}")
        elif ap_code or ap_stderr:
            fail(f"runtime case failed on {relative}: ApplePie={ap_stderr[-1000:]!r}")
    print(f"checked runtime: {len(cases)} controlled cases match the selected Python oracle")
    if receipt is not None:
        if evidence["fingerprint"] != fingerprint():
            fail("runtime inputs changed during oracle run")
        version = subprocess.run([executable, "-c", "import platform; print(platform.python_version())"],
                                 check=True, capture_output=True, text=True).stdout.strip()
        receipt.parent.mkdir(parents=True, exist_ok=True)
        receipt.write_text(json.dumps({"schema": 1, "kind": "python_oracle", "complete": True,
            "run_id": uuid.uuid4().hex, "python": version, "evidence": evidence, "checkout": checkout(),
            "cases": {c["id"]: {"status": "PASS", "oracle_applicable": not (c.get("rejected") or c.get("unsupported"))}
                      for c in cases}}, indent=2) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--profile", choices=PROFILES)
    parser.add_argument("--catalogue-only", action="store_true")
    parser.add_argument("--write-doc", action="store_true")
    parser.add_argument("--runtime-only", action="store_true")
    parser.add_argument("--runtime-json", type=Path)
    args = parser.parse_args()
    if args.runtime_only:
        pins = read_toml(SPEC / "python-toolchains.toml")["interpreters"]
        run_runtime_cases(interpreter("3.15", pins), build_checked_cli(), args.runtime_json)
        return
    rules, cases = load_catalogue()
    generated = render_index(rules, cases)
    index = ROOT / "LANGUAGE_SPEC.md"
    if args.write_doc:
        index.write_text(generated)
    elif not index.is_file() or index.read_text() != generated:
        fail("LANGUAGE_SPEC.md is missing or stale; run just spec-doc")
    print(f"catalogue: {len(rules)} rules, {len(cases)} cases")
    xfails = [case for case in cases if case.get("state") == "xfail"]
    for case in xfails:
        print(f"xfail [{case['id'].split('.')[0]}] {case['id']}: {case['reason']}")
    print(f"functional states: active={len(cases) - len(xfails)} xfail={len(xfails)}")
    if args.catalogue_only:
        return
    pins = read_toml(SPEC / "python-toolchains.toml")["interpreters"]
    verify_interpreter_failures(pins)
    run_functional_harness()
    applepie = build_checked_cli()
    check_applepie_cases(cases, applepie)
    for profile in [args.profile] if args.profile else PROFILES:
        executable = interpreter(profile, pins)
        verify_compile_oracle(executable, profile)
        compile_cases(executable, profile, cases)
        run_semantic_cases(executable, profile, cases, applepie)
        run_runtime_cases(executable, applepie, args.runtime_json)


if __name__ == "__main__":
    main()
