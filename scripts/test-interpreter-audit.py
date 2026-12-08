#!/usr/bin/env python3
"""Audit failures must never become evidence of runtime coverage."""
import copy
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import functional
from interpreter_evidence import case_digest

spec = importlib.util.spec_from_file_location("interpreter_audit", Path(__file__).with_name("interpreter-audit.py"))
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


class InventoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = functional.load_cases()

    def test_real_inventory_and_every_guard_are_registered(self):
        registry = audit.load_registry(self.cases)
        self.assertEqual({b["feature"] for b in registry["capabilities"]}, set(audit.capability_sites()))

    def test_new_unmapped_fixture_fails(self):
        expected = audit.fixture_paths() | {"crates/applepie-checker/tests/features/pass/new_unmapped.py"}
        with patch.object(audit, "fixture_paths", return_value=expected):
            with self.assertRaisesRegex(ValueError, "unmapped"):
                audit.load_registry(self.cases)

    def test_removed_runtime_case_fails(self):
        with self.assertRaisesRegex(ValueError, "unknown runtime case"):
            audit.load_registry([c for c in self.cases if c["id"] != "values.core_values"])

    def test_unknown_or_duplicate_feature_fails(self):
        registry = audit.load_registry(self.cases)
        for mutate in (lambda r: r["features"].append(r["features"][0]),
                       lambda r: r["features"][0].update(unrecognized=True)):
            value = copy.deepcopy(registry)
            mutate(value)
            with patch.object(audit.tomllib, "loads", return_value=value), patch.object(functional, "coverage_ledger", return_value={}):
                with self.assertRaisesRegex(ValueError, "invalid or duplicate"):
                    audit.load_registry(self.cases)

    def test_compile_acceptance_is_not_runtime_verification(self):
        feature = {"gaps": [], "evidence_kind": "runtime"}
        self.assertEqual(audit.feature_evidence(feature, False), "missing")
        self.assertEqual(audit.feature_evidence(feature, True), "verified")

    def test_partial_compiler_report_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "incomplete"):
            audit.validate_scan({"schema": 1, "complete": False, "fixtures": []}, set())

    def test_negative_guard_probe_cannot_be_replaced_by_acceptance(self):
        path = "scripts/test-interpreter-audit.py"
        registry = {"capabilities": [{"feature": "slices", "probe": {
            "path": path, "outcome": "analysis_error", "code": "AP0001"}}]}
        row = {"path": path, "source": Path(__file__).read_text(), "stage": "compile", "outcome": "accepted"}
        with self.assertRaisesRegex(ValueError, "probe outcome changed"):
            audit.validate_probes({"probes": [row]}, registry)
        row.update(stage="analysis", outcome="analysis_error", diagnostics=[{
            "code": "AP0001", "message": "analysis failed before completion: internal failure"}])
        with self.assertRaisesRegex(ValueError, "internal analysis failure"):
            audit.validate_probes({"probes": [row]}, registry)

    def test_compiler_failure_and_stale_compiled_bytes_are_rejected(self):
        row = {"path": "scripts/test-interpreter-audit.py", "source": Path(__file__).read_text(),
               "stage": "compile", "outcome": "compiler_error"}
        with self.assertRaisesRegex(ValueError, "compiler failure"):
            audit.validate_scan({"schema": 1, "complete": True, "fixtures": [row]}, {row["path"]})
        row.update(outcome="accepted", source="changed")
        with self.assertRaisesRegex(ValueError, "compiled source changed"):
            audit.validate_scan({"schema": 1, "complete": True, "fixtures": [row]}, {row["path"]})

    def test_explicit_requirement_markers_reject_duplicates_and_malformed_ids(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for marker in ("P01 P01", "invalid", "P01 -->\n<!-- functional-requirements: P02"):
                (root / "plan.md").write_text(f"<!-- functional-requirements: {marker} -->")
                with patch.object(functional, "ROOT", root), patch.object(functional, "PLAN_FILES", ("plan.md",)):
                    with self.assertRaises(ValueError):
                        functional.planned_requirements()


class ReceiptTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        folder = Path(self.directory.name)
        (folder / "main.py").write_text("print(42)\n")
        (folder / "stdout.txt").write_text("42\n")
        self.case = {"id": "values.example", "folder": folder, "outcome": "success",
                     "state": "active", "milestone": 61, "expected_stdout": "42\n"}
        self.evidence = {"schema": 1, "fingerprint": "current",
                         "case_digests": {self.case["id"]: case_digest(self.case)}}
        self.runtime = {"schema": 1, "complete": True, "run_id": "runtime", "evidence": self.evidence,
                        "parity": True, "coverage_missing": {}, "observations": {}, "statuses": {self.case["id"]: {}}}
        for target in ("host", "simulator"):
            self.runtime["observations"][target] = {self.case["id"]: {
                "run_id": "runtime", "case_id": self.case["id"], "milestone": 61,
                "platform": target, "stage": "runtime", "outcome": "success", "vm_started": True,
                "stdout": "42\n", "detail": None}}
            self.runtime["statuses"][self.case["id"]][target] = "PASS"
        self.oracle = {"schema": 1, "kind": "python_oracle", "complete": True, "run_id": "oracle",
                       "python": "3.15.0", "evidence": copy.deepcopy(self.evidence),
                       "cases": {self.case["id"]: {"status": "PASS", "oracle_applicable": True}}}

    def tearDown(self):
        self.directory.cleanup()

    def validate(self):
        audit.validate_receipts(self.runtime, self.oracle, [self.case], "current")

    def test_complete_matching_receipts_pass(self):
        self.validate()

    def test_golden_change_is_stale(self):
        (self.case["folder"] / "stdout.txt").write_text("43\n")
        with self.assertRaisesRegex(ValueError, "changed source/manifest/golden"):
            self.validate()

    def test_unknown_missing_or_partial_oracle_is_rejected(self):
        for field, value in (("schema", 2), ("complete", False), ("python", "3.15.0rc2"), ("cases", {})):
            with self.subTest(field=field):
                saved = copy.deepcopy(self.oracle)
                self.oracle[field] = value
                with self.assertRaises(ValueError):
                    self.validate()
                self.oracle = saved

    def test_wrong_target_run_and_output_are_rejected(self):
        for field, value in (("platform", "host"), ("run_id", "stale"), ("stdout", "wrong")):
            with self.subTest(field=field):
                observation = self.runtime["observations"]["simulator"][self.case["id"]]
                saved = observation[field]
                observation[field] = value
                with self.assertRaises(ValueError):
                    self.validate()
                observation[field] = saved

    def test_missing_simulator_and_changed_compiler_are_rejected(self):
        self.runtime["evidence"]["fingerprint"] = "old"
        with self.assertRaisesRegex(ValueError, "stale"):
            self.validate()
        self.runtime["evidence"]["fingerprint"] = "current"
        del self.runtime["observations"]["simulator"]
        with self.assertRaisesRegex(ValueError, "host/simulator"):
            self.validate()


if __name__ == "__main__":
    unittest.main()
