#!/usr/bin/env python3
"""Determine which CI checks a set of changed repository paths requires."""

from __future__ import annotations

import argparse
from collections.abc import Iterable
from dataclasses import dataclass
import os
from pathlib import Path
import re
import subprocess
import sys

RUST_SKIP_RE = re.compile(
    r"^(?:"
    r".*\.md"
    r"|LICENSE"
    r"|app/.*"
    r"|e2e/.*"
    r"|build\.gradle\.kts"
    r"|settings\.gradle\.kts"
    r"|gradle\.properties"
    r"|gradlew(?:\.bat)?"
    r"|gradle/.*"
    r"|\.github/ISSUE_TEMPLATE/.*"
    r"|\.github/pull_request_template\.md"
    r"|\.github/actions/check-android/.*"
    r"|\.github/scripts/android-checks\.sh"
    r"|\.github/scripts/e2e\.sh"
    r"|\.github/scripts/new-issue\.sh"
    r"|\.github/scripts/merge_queue\.py"
    r"|\.github/scripts/test_merge_queue\.py"
    r"|\.github/workflows/merge-queue\.yml"
    r"|\.github/workflows/release\.yml"
    r")$"
)

ANDROID_SKIP_RE = re.compile(
    r"^(?:"
    r".*\.md"
    r"|LICENSE"
    r"|clippy\.toml"
    r"|rustfmt\.toml"
    r"|\.github/ISSUE_TEMPLATE/.*"
    r"|\.github/pull_request_template\.md"
    r"|\.github/actions/check-rust/.*"
    r"|\.github/scripts/rust-checks\.sh"
    r"|\.github/scripts/new-issue\.sh"
    r"|\.github/scripts/merge_queue\.py"
    r"|\.github/scripts/test_merge_queue\.py"
    r"|\.github/workflows/merge-queue\.yml"
    r"|\.github/workflows/release\.yml"
    r")$"
)

QUEUE_TEST_RE = re.compile(
    r"^(?:"
    r"\.github/scripts/changed_checks\.py"
    r"|\.github/scripts/merge_queue\.py"
    r"|\.github/scripts/test_merge_queue\.py"
    r"|\.github/workflows/merge-queue\.yml"
    r"|\.github/workflows/ci\.yml"
    r")$"
)

CI_SENSITIVE_RE = re.compile(
    r"^(?:"
    r"\.github/workflows/ci\.yml"
    r"|\.github/actions/.*"
    r"|\.github/scripts/rust-checks\.sh"
    r"|\.github/scripts/android-checks\.sh"
    r"|\.github/scripts/e2e\.sh"
    r"|\.github/scripts/changed_checks\.py"
    r")$"
)


@dataclass(frozen=True)
class CheckPlan:
    run_rust: bool
    run_android: bool
    run_queue_tests: bool
    affects_ci: bool


def classify_paths(paths: Iterable[str]) -> CheckPlan:
    cleaned = [p.strip() for p in paths if p.strip()]
    if not cleaned:
        return CheckPlan(
            run_rust=False,
            run_android=False,
            run_queue_tests=False,
            affects_ci=False,
        )
    return CheckPlan(
        run_rust=any(not RUST_SKIP_RE.match(p) for p in cleaned),
        run_android=any(not ANDROID_SKIP_RE.match(p) for p in cleaned),
        run_queue_tests=any(QUEUE_TEST_RE.match(p) for p in cleaned),
        affects_ci=any(CI_SENSITIVE_RE.match(p) for p in cleaned),
    )


def git_changed_paths(base_ref: str, head_ref: str, cwd: str | None = None) -> list[str]:
    result = subprocess.run(
        ["git", "diff", "--name-only", base_ref, head_ref],
        cwd=cwd,
        check=True,
        capture_output=True,
        text=True,
    )
    return [line for line in result.stdout.splitlines() if line.strip()]


def classify_git_diff(base_ref: str, head_ref: str, cwd: str | None = None) -> CheckPlan:
    return classify_paths(git_changed_paths(base_ref, head_ref, cwd=cwd))


def _has_second_parent(cwd: str | None = None) -> bool:
    result = subprocess.run(
        ["git", "rev-parse", "--verify", "-q", "HEAD^2"],
        cwd=cwd,
        capture_output=True,
        text=True,
    )
    return result.returncode == 0


def _format_bool(value: bool) -> str:
    return "true" if value else "false"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--event", default="", help="GitHub event name (e.g. pull_request)")
    parser.add_argument("--base", default="HEAD^1", help="Base git ref for diff")
    parser.add_argument("--head", default="HEAD", help="Head git ref for diff")
    parser.add_argument(
        "--github-output",
        default=os.environ.get("GITHUB_OUTPUT", ""),
        help="Path to GITHUB_OUTPUT file (defaults to $GITHUB_OUTPUT)",
    )
    args = parser.parse_args(argv)

    if args.event and (args.event != "pull_request" or not _has_second_parent()):
        plan = CheckPlan(
            run_rust=True,
            run_android=True,
            run_queue_tests=True,
            affects_ci=False,
        )
    else:
        paths = git_changed_paths(args.base, args.head)
        plan = classify_paths(paths)

    lines = [
        f"run_rust={_format_bool(plan.run_rust)}",
        f"run_android={_format_bool(plan.run_android)}",
        f"run_queue_tests={_format_bool(plan.run_queue_tests)}",
        f"affects_ci={_format_bool(plan.affects_ci)}",
    ]

    if args.github_output:
        with Path(args.github_output).open("a", encoding="utf-8") as fh:
            for line in lines:
                fh.write(line + "\n")
    else:
        for line in lines:
            print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
