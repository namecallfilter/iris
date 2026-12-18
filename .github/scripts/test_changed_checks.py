#!/usr/bin/env python3
"""Unit tests for which CI checks changed_checks.py runs for a set of changed paths."""

from __future__ import annotations

from pathlib import Path
import sys
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from changed_checks import CheckPlan, classify_paths  # noqa: E402


class ChangedChecksTest(unittest.TestCase):
    def test_docs_only_skips_all(self) -> None:
        plan = classify_paths(["README.md", "AGENTS.md", ".github/pull_request_template.md", "LICENSE"])
        self.assertEqual(plan, CheckPlan(False, False, False))

    def test_rust_source_runs_rust_and_android(self) -> None:
        plan = classify_paths(["src/lib.rs", "Cargo.toml"])
        self.assertEqual(plan, CheckPlan(True, True, False))

    def test_rust_lint_config_only_runs_rust(self) -> None:
        plan = classify_paths(["clippy.toml", "rustfmt.toml"])
        self.assertEqual(plan, CheckPlan(True, False, False))

    def test_android_only_skips_rust(self) -> None:
        plan = classify_paths(["app/src/main/AndroidManifest.xml", "e2e/tests/launch.e2e.ts", ".github/scripts/android-checks.sh"])
        self.assertEqual(plan, CheckPlan(False, True, False))

    def test_changed_checks_tests_only_run_script_tests(self) -> None:
        plan = classify_paths([".github/scripts/test_changed_checks.py"])
        self.assertEqual(plan, CheckPlan(False, False, True))

    def test_changed_checks_script_runs_everything(self) -> None:
        plan = classify_paths([".github/scripts/changed_checks.py"])
        self.assertEqual(plan, CheckPlan(True, True, True))

    def test_empty_diff_skips_all(self) -> None:
        self.assertEqual(classify_paths([]), CheckPlan(False, False, False))


if __name__ == "__main__":
    unittest.main()
