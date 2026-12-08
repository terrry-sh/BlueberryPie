#!/usr/bin/env python3
"""Controller contract checks that do not require an installed simulator."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import subprocess

import functional


class ControllerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = {case["id"]: case for case in functional.load_cases()}

    def test_migration_and_coverage_inventory(self):
        self.assertGreaterEqual(len(self.cases), 49)
        self.assertEqual(len(json.loads((functional.CORPUS / "migration.json").read_text())), 49)

    def test_missing_stale_and_wrong_case_results_fail(self):
        case = self.cases["values.core_values"]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "result.json"
            with self.assertRaisesRegex(ValueError, "missing"):
                functional.read_result(path, case, "run", "host")
            value = {"schema": 1, "run_id": "old", "case_id": case["id"],
                "milestone": case["milestone"], "platform": "host"}
            path.write_text(json.dumps(value))
            with self.assertRaisesRegex(ValueError, "stale"):
                functional.read_result(path, case, "run", "host")
            value["run_id"] = "run"
            value["case_id"] = "wrong.case"
            path.write_text(json.dumps(value))
            with self.assertRaisesRegex(ValueError, "mismatched"):
                functional.read_result(path, case, "run", "host")

    def test_stdout_and_stage_mismatch_fail(self):
        case = self.cases["values.core_values"]
        actual = {"stage": "runtime", "outcome": "success", "vm_started": True,
                  "stdout": case["expected_stdout"], "detail": None}
        self.assertEqual(functional.check_observation(case, actual)[0], "PASS")
        actual["stdout"] += "extra"
        self.assertEqual(functional.check_observation(case, actual)[0], "FAIL")
        actual["stdout"] = case["expected_stdout"]
        actual["vm_started"] = False
        self.assertEqual(functional.check_observation(case, actual)[0], "FAIL")

    def test_known_gap_is_precise(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            (folder / "observed.txt").write_text("observed\n")
            case = {"outcome": "success", "state": "known_gap", "folder": folder,
                    "expected_stdout": "desired\n", "gap": {"reason": "controlled mismatch",
                    "observed": {"outcome": "success", "stdout": "observed.txt"}}}
            actual = {"stage": "runtime", "outcome": "success", "vm_started": True,
                      "stdout": "observed\n", "detail": None}
            self.assertEqual(functional.check_observation(case, actual)[0], "KNOWN GAP")
            actual["stdout"] += "changed"
            self.assertEqual(functional.check_observation(case, actual)[0], "CHANGED GAP")
            actual["stdout"] = case["expected_stdout"]
            self.assertEqual(functional.check_observation(case, actual)[0], "UNEXPECTED PASS")

    def test_duplicate_orphan_and_missing_files_fail_inventory(self):
        sample = self.cases["values.core_values"]["folder"]
        with tempfile.TemporaryDirectory() as directory:
            corpus = Path(directory)
            first = corpus / "values" / "first"
            first.mkdir(parents=True)
            for leaf in ("case.toml", "main.py", "stdout.txt"):
                (first / leaf).write_bytes((sample / leaf).read_bytes())
            with patch.object(functional, "CORPUS", corpus):
                (first / "orphan.txt").write_text("extra")
                with self.assertRaisesRegex(ValueError, "orphaned"):
                    functional.load_cases()
                (first / "orphan.txt").unlink()
                (first / "stdout.txt").unlink()
                with self.assertRaisesRegex(ValueError, "missing"):
                    functional.load_cases()
                (first / "stdout.txt").write_bytes((sample / "stdout.txt").read_bytes())
                second = corpus / "values" / "second"
                second.mkdir()
                for leaf in ("case.toml", "main.py", "stdout.txt"):
                    (second / leaf).write_bytes((sample / leaf).read_bytes())
                with self.assertRaisesRegex(ValueError, "duplicate"):
                    functional.load_cases()

    def test_host_timeout_is_infrastructure_failure(self):
        case = self.cases["values.core_values"]
        with tempfile.TemporaryDirectory() as directory:
            with patch.object(functional, "command"), patch.object(
                functional.subprocess, "run", side_effect=subprocess.TimeoutExpired("worker", 3)
            ):
                with self.assertRaisesRegex(ValueError, "timed out"):
                    functional.run_host([case], "run", Path(directory))

    def test_simulator_launch_and_execution_timeouts_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "missing"
            with self.assertRaisesRegex(ValueError, "simulator launch timeout"):
                functional.wait_for_file(path, .001, "simulator launch")
            with self.assertRaisesRegex(ValueError, "simulator execution timeout"):
                functional.wait_for_file(path, .001, "simulator execution")

    def test_simulator_fast_exit_uses_run_marker(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            launch = subprocess.CompletedProcess([], 3, stdout="", stderr="No such process")
            with patch.object(functional.subprocess, "run", return_value=launch):
                (folder / "started.txt").write_text("current")
                functional.launch_app({}, "device", "bundle", folder, "values.core_values", "current")
                (folder / "started.txt").write_text("stale")
                with self.assertRaisesRegex(ValueError, "stale start marker"):
                    functional.launch_app({}, "device", "bundle", folder, "values.core_values", "current")
                (folder / "started.txt").unlink()
                with patch.object(functional, "wait_for_file", side_effect=ValueError("timeout")):
                    with self.assertRaisesRegex(ValueError, "No such process"):
                        functional.launch_app({}, "device", "bundle", folder, "values.core_values", "current")

    def test_simulator_crash_cleans_only_owned_app_and_device(self):
        case = self.cases["values.core_values"]
        with tempfile.TemporaryDirectory() as directory:
            container = Path(directory) / "app-container"
            devices = {"devices": {"com.apple.CoreSimulator.SimRuntime.iOS-27-0": [{
                "isAvailable": True, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-Test",
                "udid": "existing", "state": "Shutdown"}]}}

            def fake_command(arguments, **kwargs):
                if arguments[:3] == ["xcrun", "simctl", "list"]:
                    output = json.dumps(devices)
                elif arguments[:3] == ["xcrun", "simctl", "create"]:
                    output = "temporary-device\n"
                elif arguments[:3] == ["xcrun", "simctl", "get_app_container"]:
                    output = str(container) + "\n"
                elif arguments[:3] == ["rustup", "target", "list"]:
                    output = "aarch64-apple-ios-sim\n"
                else:
                    output = ""
                return subprocess.CompletedProcess(arguments, 0, stdout=output)

            with patch.dict(functional.os.environ, {"APPLEPIE_SIMULATOR_UDID": ""}), \
                 patch.object(functional, "sim_env", return_value={}), \
                 patch.object(functional.platform, "machine", return_value="arm64"), \
                 patch.object(functional, "command", side_effect=fake_command), \
                 patch.object(functional, "wait_for_file", side_effect=ValueError("app crashed")), \
                 patch("builtins.print"), \
                 patch.object(functional.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as cleanup:
                with self.assertRaisesRegex(ValueError, "app crashed"):
                    functional.run_simulator([case], "1234567890abcdef", Path(directory))
            actions = [call.args[0][2] for call in cleanup.call_args_list]
            self.assertEqual(actions, ["launch", "terminate", "uninstall", "shutdown", "delete"])
            self.assertFalse((container / "Documents" / "applepie-functional").exists())


if __name__ == "__main__":
    unittest.main()
