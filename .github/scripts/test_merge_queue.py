#!/usr/bin/env python3
"""Unit and local-git integration tests for the Iris merge queue."""

from __future__ import annotations

from contextlib import redirect_stdout
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from changed_checks import CheckPlan, classify_paths  # noqa: E402
import merge_queue as mq  # noqa: E402


def make_pr(
    number: int,
    *,
    title: str = "pr",
    body: str = "",
    draft: bool = False,
    base_ref: str = "master",
    head_ref: str | None = None,
    head_sha: str | None = None,
    head_repo: str = "owner/repo",
    auto_merge_enabled_at: str | None = "2026-12-09T12:00:00Z",
    auto_merge_method: str = "MERGE",
    updated_at: str = "2026-12-09T12:00:00Z",
    state: str = "open",
    merged: bool = False,
) -> mq.PullRequest:
    return mq.PullRequest(
        number=number,
        title=title,
        body=body,
        draft=draft,
        base_ref=base_ref,
        head_ref=head_ref or f"branch-{number}",
        head_sha=head_sha or f"sha{number:037d}",
        head_repo_full_name=head_repo,
        updated_at=updated_at,
        auto_merge_enabled_at=auto_merge_enabled_at,
        auto_merge_method=auto_merge_method,
        state=state,
        merged=merged,
    )


def passing_jobs(run_id: int = 1) -> list[dict[str, Any]]:
    return [
        {
            "id": 10,
            "name": "rust",
            "status": "completed",
            "conclusion": "success",
            "html_url": f"https://example.test/runs/{run_id}/rust",
        },
        {
            "id": 11,
            "name": "android",
            "status": "completed",
            "conclusion": "success",
            "html_url": f"https://example.test/runs/{run_id}/android",
        },
    ]


@dataclass
class FakeGitHub:
    repo: str = "owner/repo"
    run_url: str = "https://example.test/runs/1"
    prs: dict[int, mq.PullRequest] = field(default_factory=dict)
    ref_states: dict[int, str] = field(default_factory=dict)
    ci_runs: dict[str, list[dict[str, Any]]] = field(default_factory=dict)
    push_ci_runs: dict[str, list[dict[str, Any]]] = field(default_factory=dict)
    run_jobs: dict[int, list[dict[str, Any]]] = field(default_factory=dict)
    commit_times: dict[str, datetime] = field(default_factory=dict)
    branch_shas: dict[str, str] = field(default_factory=dict)
    closing_issues: dict[int, list[int]] = field(default_factory=dict)
    merge_behavior: dict[int, list[tuple[bool, str]]] = field(default_factory=dict)
    on_merge_callback: Any = None
    on_status_callback: Any = None

    statuses: list[tuple[str, str, str]] = field(default_factory=list)
    disabled_auto_merge: list[int] = field(default_factory=list)
    comments: list[tuple[int, str]] = field(default_factory=list)
    merged_prs: list[tuple[int, str, str]] = field(default_factory=list)
    retargeted: list[tuple[int, str]] = field(default_factory=list)
    deleted_branches: list[str] = field(default_factory=list)
    closed_issues: list[int] = field(default_factory=list)
    dispatched: list[tuple[str, str, dict[str, str] | None]] = field(default_factory=list)
    action_log: list[str] = field(default_factory=list)

    def list_open_prs(self) -> list[mq.PullRequest]:
        return [pr for pr in self.prs.values() if pr.state == "open"]

    def get_pr(self, number: int) -> mq.PullRequest:
        return self.prs[number]

    def get_pr_ref_state(self, number: int) -> str:
        if number in self.ref_states:
            return self.ref_states[number]
        pr = self.prs.get(number)
        if pr is None:
            return "invalid"
        if pr.merged:
            return "merged"
        return "open" if pr.state == "open" else "closed"

    def get_ci_runs_for_sha(self, sha: str, event: str = "pull_request") -> list[dict[str, Any]]:
        if event == "push":
            return self.push_ci_runs.get(sha, [])
        return self.ci_runs.get(sha, [{"id": 1, "status": "completed", "conclusion": "success"}])

    def get_run_jobs(self, run_id: int) -> list[dict[str, Any]]:
        return self.run_jobs.get(run_id, passing_jobs(run_id))

    def get_commit_timestamp(self, sha: str) -> datetime | None:
        return self.commit_times.get(sha)

    def set_status(self, sha: str, state: str, description: str) -> None:
        self.statuses.append((sha, state, description))
        self.action_log.append(f"status:{sha}:{state}")
        if self.on_status_callback:
            self.on_status_callback(sha, state, description)

    def disable_auto_merge(self, number: int) -> None:
        self.disabled_auto_merge.append(number)
        if number in self.prs:
            pr = self.prs[number]
            self.prs[number] = mq.PullRequest(**{**pr.__dict__, "auto_merge_enabled_at": None})

    def list_pr_comments(self, number: int) -> list[str]:
        return [body for num, body in self.comments if num == number]

    def comment_pr(self, number: int, body: str) -> None:
        self.comments.append((number, body))

    def merge_pr(self, number: int, head_sha: str, merge_method: str = "MERGE") -> tuple[bool, str]:
        if number in self.merge_behavior and self.merge_behavior[number]:
            ok, msg = self.merge_behavior[number].pop(0)
            if not ok:
                return False, msg
        self.merged_prs.append((number, head_sha, merge_method))
        self.action_log.append(f"merge:{number}")
        if number in self.prs:
            pr = self.prs[number]
            self.prs[number] = mq.PullRequest(**{**pr.__dict__, "state": "closed", "merged": True})
        if self.on_merge_callback:
            self.on_merge_callback(number, head_sha)
        return True, ""

    def list_open_prs_by_base(self, base_branch: str) -> list[int]:
        return [pr.number for pr in self.prs.values() if pr.state == "open" and pr.base_ref == base_branch]

    def retarget_pr_base(self, number: int, new_base: str) -> None:
        self.retargeted.append((number, new_base))
        self.action_log.append(f"retarget:{number}->{new_base}")
        if number in self.prs:
            pr = self.prs[number]
            self.prs[number] = mq.PullRequest(**{**pr.__dict__, "base_ref": new_base})

    def get_branch_sha(self, branch: str) -> str | None:
        return self.branch_shas.get(branch)

    def delete_branch(self, branch: str) -> None:
        self.deleted_branches.append(branch)
        self.action_log.append(f"delete:{branch}")
        self.branch_shas.pop(branch, None)

    def list_closing_issues(self, number: int) -> list[int]:
        return self.closing_issues.get(number, [])

    def close_issue(self, number: int) -> None:
        self.closed_issues.append(number)
        self.action_log.append(f"close-issue:{number}")

    def dispatch_workflow(self, workflow: str, ref: str, inputs: dict[str, str] | None = None) -> None:
        self.dispatched.append((workflow, ref, inputs))


@dataclass
class FakeGit:
    master_sha: str = "m" * 40
    master_tree: str = "t" * 40
    pr_heads: dict[int, str] = field(default_factory=dict)
    ancestors: set[tuple[str, str]] = field(default_factory=set)
    direct_conflicts: dict[str, list[str]] = field(default_factory=dict)
    batch_conflicts: set[tuple[str, str]] = field(default_factory=set)
    diff_plans: dict[tuple[str, str], CheckPlan] = field(default_factory=dict)
    default_plan: CheckPlan = field(
        default_factory=lambda: CheckPlan(run_rust=True, run_android=False, run_queue_tests=False, affects_ci=False)
    )
    current_merged: list[str] = field(default_factory=list)

    def configure_identity(self) -> None:
        pass

    def fetch_master(self) -> str:
        return self.master_sha

    def fetch_pr_head(self, number: int) -> str:
        return self.pr_heads[number]

    def fetch_sha(self, sha: str) -> None:
        pass

    def is_ancestor(self, ancestor: str, descendant: str) -> bool:
        return (ancestor, descendant) in self.ancestors

    def checkout_detached(self, ref: str) -> None:
        self.current_merged = []

    def try_merge_no_ff(self, ref: str) -> tuple[bool, list[str]]:
        if ref in self.direct_conflicts:
            return False, self.direct_conflicts[ref]
        for prev in self.current_merged:
            if (prev, ref) in self.batch_conflicts or (ref, prev) in self.batch_conflicts:
                return False, ["shared.rs"]
        self.current_merged.append(ref)
        return True, []

    def rev_parse(self, rev: str) -> str:
        if rev.endswith("^{tree}"):
            return self.master_tree
        return self.master_sha

    def classify_diff(self, base_ref: str, head_ref: str) -> CheckPlan:
        return self.diff_plans.get((base_ref, head_ref), self.default_plan)


class ChangedChecksTest(unittest.TestCase):
    def test_docs_only_skips_all(self) -> None:
        plan = classify_paths(["README.md", "AGENTS.md", ".github/pull_request_template.md", "LICENSE"])
        self.assertEqual(plan, CheckPlan(False, False, False, False))

    def test_rust_source_runs_rust_and_android(self) -> None:
        plan = classify_paths(["src/lib.rs", "Cargo.toml"])
        self.assertEqual(plan, CheckPlan(True, True, False, False))

    def test_rust_lint_config_only_runs_rust(self) -> None:
        plan = classify_paths(["clippy.toml", "rustfmt.toml"])
        self.assertEqual(plan, CheckPlan(True, False, False, False))

    def test_android_only_skips_rust(self) -> None:
        plan = classify_paths(["app/src/main/AndroidManifest.xml", "e2e/tests/launch.e2e.ts", ".github/scripts/android-checks.sh"])
        self.assertEqual(plan, CheckPlan(False, True, False, True))

    def test_merge_queue_only_runs_queue_tests(self) -> None:
        plan = classify_paths([".github/scripts/merge_queue.py", ".github/workflows/merge-queue.yml"])
        self.assertEqual(plan, CheckPlan(False, False, True, False))

    def test_changed_checks_script_runs_everything_and_affects_ci(self) -> None:
        plan = classify_paths([".github/scripts/changed_checks.py"])
        self.assertEqual(plan, CheckPlan(True, True, True, True))

    def test_empty_diff_skips_all(self) -> None:
        self.assertEqual(classify_paths([]), CheckPlan(False, False, False, False))


class ParsingAndOrderingTest(unittest.TestCase):
    def test_parse_depends_on_ignores_html_comments(self) -> None:
        body = """
        ## Intent
        <!-- If stacked on another PR, add: Depends-On: #999 -->
        Depends-On: #12, #34
        depends-on: #34 #56
        """
        self.assertEqual(mq.parse_depends_on(body), [12, 34, 56])

    def test_order_with_dependencies_respects_fifo_and_edges(self) -> None:
        pr1 = make_pr(1)
        pr2 = make_pr(2)
        pr3 = make_pr(3)
        ordered, held, cycled = mq.order_with_dependencies(
            candidates={1: pr1, 2: pr2, 3: pr3},
            queue_timestamps={
                1: "2026-12-09T10:00:00Z",
                2: "2026-12-09T10:05:00Z",
                3: "2026-12-09T10:02:00Z",
            },
            open_deps={1: [2], 2: [], 3: []},
        )
        self.assertEqual([p.number for p in ordered], [3, 2, 1])
        self.assertEqual(held, {})
        self.assertEqual(cycled, [])

    def test_order_with_dependencies_propagates_holds_and_detects_cycles(self) -> None:
        pr1 = make_pr(1)
        pr2 = make_pr(2)
        pr3 = make_pr(3)
        pr4 = make_pr(4)
        ordered, held, cycled = mq.order_with_dependencies(
            candidates={1: pr1, 2: pr2, 3: pr3, 4: pr4},
            queue_timestamps={i: f"2026-12-09T10:0{i}:00Z" for i in (1, 2, 3, 4)},
            open_deps={1: [99], 2: [1], 3: [4], 4: [3]},
        )
        self.assertEqual(ordered, [])
        self.assertEqual(set(held.keys()), {1, 2})
        self.assertEqual(cycled, [3, 4])


class EvaluateCiTest(unittest.TestCase):
    def test_reads_jobs_from_latest_ci_run_and_ignores_unrelated_jobs(self) -> None:
        sha = "a" * 40
        gh = FakeGitHub(
            ci_runs={sha: [{"id": 5, "status": "completed", "conclusion": "success"}]},
            run_jobs={
                5: [
                    {"id": 1, "name": "rust", "status": "completed", "conclusion": "failure"},
                    {"id": 2, "name": "rust", "status": "completed", "conclusion": "success"},
                    {"id": 3, "name": "android", "status": "completed", "conclusion": "success"},
                    {"id": 4, "name": "nightly", "status": "completed", "conclusion": "skipped"},
                ]
            },
        )
        self.assertEqual(mq.evaluate_pr_ci(gh, sha).state, "passed")

    def test_optional_queue_tests_failure_blocks(self) -> None:
        sha = "b" * 40
        gh = FakeGitHub(
            ci_runs={sha: [{"id": 7, "status": "completed", "conclusion": "failure"}]},
            run_jobs={
                7: passing_jobs(7)
                + [
                    {
                        "id": 12,
                        "name": "queue-tests",
                        "status": "completed",
                        "conclusion": "failure",
                        "html_url": "https://example.test/qt",
                    }
                ]
            },
        )
        ev = mq.evaluate_pr_ci(gh, sha)
        self.assertEqual(ev.state, "failed")
        self.assertIn("queue-tests", ev.reason)

    def test_fresh_push_without_ci_is_pending_then_stale_fails(self) -> None:
        sha = "c" * 40
        now = datetime(2026, 12, 9, 12, 0, 0, tzinfo=timezone.utc)
        gh = FakeGitHub(
            ci_runs={sha: []},
            commit_times={sha: now - timedelta(seconds=20)},
        )
        self.assertEqual(mq.evaluate_pr_ci(gh, sha, now=now).state, "pending")

        gh.commit_times[sha] = now - timedelta(seconds=180)
        self.assertEqual(mq.evaluate_pr_ci(gh, sha, now=now).state, "failed")

    def test_workflow_job_names_do_not_collide_with_ci_jobs(self) -> None:
        wf = (SCRIPT_DIR.parent / "workflows" / "merge-queue.yml").read_text(encoding="utf-8")
        for forbidden in ("\n  rust:", "\n  android:", "\n  queue-tests:"):
            self.assertNotIn(forbidden, wf)


class PlanAndLandTest(unittest.TestCase):
    def test_plan_ejects_draft_fork_conflict_before_ci_and_holds_stacked(self) -> None:
        pr_draft = make_pr(1, draft=True)
        pr_fork = make_pr(2, head_repo="other/repo")
        pr_base = make_pr(3, auto_merge_enabled_at=None)  # open base PR (not queued)
        pr_stacked = make_pr(4, base_ref="branch-3")
        pr_conflict = make_pr(5)
        pr_good = make_pr(6, auto_merge_method="SQUASH")

        gh = FakeGitHub(
            prs={p.number: p for p in (pr_draft, pr_fork, pr_base, pr_stacked, pr_conflict, pr_good)},
            ci_runs={pr_conflict.head_sha: [], pr_good.head_sha: [{"id": 1, "status": "completed", "conclusion": "success"}]},
            run_jobs={1: passing_jobs(1)},
        )
        git = FakeGit(
            pr_heads={5: pr_conflict.head_sha, 6: pr_good.head_sha},
            direct_conflicts={pr_conflict.head_sha: ["crates/gpui-native-core/src/lib.rs"]},
        )

        out = mq.run_plan(gh, git)
        self.assertEqual(out["action"], "test")
        batch = json.loads(out["batch_json"])
        self.assertEqual([b["number"] for b in batch], [6])
        self.assertEqual(batch[0]["merge_method"], "SQUASH")
        self.assertEqual(set(gh.disabled_auto_merge), {1, 2, 5})
        conflict_comment = next(body for num, body in gh.comments if num == 5)
        self.assertIn("crates/gpui-native-core/src/lib.rs", conflict_comment)
        self.assertTrue(any(sha == pr_stacked.head_sha and st == "pending" for sha, st, _ in gh.statuses))

    def test_plan_posts_one_ejection_comment_per_head_and_reason(self) -> None:
        pr = make_pr(5)
        new_head = "f" * 40
        gh = FakeGitHub(prs={5: pr})
        # A failed `--disable-auto` leaves auto-merge on, so every run ejects the PR again.
        gh.disable_auto_merge = gh.disabled_auto_merge.append
        git = FakeGit(
            pr_heads={5: pr.head_sha},
            direct_conflicts={pr.head_sha: ["a.rs"], new_head: ["a.rs"]},
        )

        mq.run_plan(gh, git)
        mq.run_plan(gh, git)
        self.assertEqual(gh.disabled_auto_merge, [5, 5])
        self.assertEqual(len(gh.comments), 1)

        git.pr_heads[5] = new_head
        mq.run_plan(gh, git)
        self.assertEqual(len(gh.comments), 2)

        git.direct_conflicts[new_head] = ["b.rs"]
        mq.run_plan(gh, git)
        self.assertEqual(len(gh.comments), 3)

    def test_plan_fast_path_skipped_when_ci_files_changed(self) -> None:
        pr = make_pr(10)
        gh = FakeGitHub(prs={10: pr})
        git = FakeGit(
            pr_heads={10: pr.head_sha},
            ancestors={("m" * 40, pr.head_sha)},
            diff_plans={("m" * 40, pr.head_sha): CheckPlan(True, False, False, False)},
        )
        out = mq.run_plan(gh, git)
        self.assertEqual(out["action"], "fast_merge")
        self.assertEqual(out["run_rust"], "false")

        git.diff_plans[("m" * 40, pr.head_sha)] = CheckPlan(True, True, True, True)
        git.diff_plans[("m" * 40, "HEAD")] = CheckPlan(True, True, True, True)
        out2 = mq.run_plan(gh, git)
        self.assertEqual(out2["action"], "test")
        self.assertEqual(out2["run_rust"], "true")
        self.assertEqual(out2["run_android"], "true")
        self.assertEqual(out2["run_queue_tests"], "true")

    def test_plan_batch_defers_batch_internal_conflict_without_ejecting(self) -> None:
        pr1 = make_pr(1, auto_merge_enabled_at="2026-12-09T10:01:00Z")
        pr2 = make_pr(2, auto_merge_enabled_at="2026-12-09T10:02:00Z")
        pr3 = make_pr(3, auto_merge_enabled_at="2026-12-09T10:03:00Z")
        gh = FakeGitHub(prs={1: pr1, 2: pr2, 3: pr3})
        git = FakeGit(
            pr_heads={1: pr1.head_sha, 2: pr2.head_sha, 3: pr3.head_sha},
            batch_conflicts={(pr1.head_sha, pr2.head_sha)},
        )
        out = mq.run_plan(gh, git)
        self.assertEqual([b["number"] for b in json.loads(out["batch_json"])], [1, 3])
        self.assertEqual(out["more_waiting"], "true")
        self.assertEqual(gh.disabled_auto_merge, [])

    def test_plan_non_blocking_when_first_pr_ci_is_pending(self) -> None:
        pr1 = make_pr(1)
        pr2 = make_pr(2)
        gh = FakeGitHub(
            prs={1: pr1, 2: pr2},
            ci_runs={
                pr1.head_sha: [{"id": 1, "status": "in_progress", "conclusion": None}],
                pr2.head_sha: [{"id": 2, "status": "completed", "conclusion": "success"}],
            },
            run_jobs={2: passing_jobs(2)},
        )
        git = FakeGit(pr_heads={1: pr1.head_sha, 2: pr2.head_sha})
        out = mq.run_plan(gh, git)
        self.assertEqual([b["number"] for b in json.loads(out["batch_json"])], [2])
        self.assertEqual(gh.disabled_auto_merge, [])

    def test_land_releases_status_sequentially_retargets_and_closes_issues(self) -> None:
        pr1 = make_pr(1, head_ref="feat-1", auto_merge_method="MERGE")
        pr2 = make_pr(2, head_ref="feat-2", auto_merge_method="SQUASH")
        pr3_stacked = make_pr(3, base_ref="feat-1", auto_merge_enabled_at=None)

        git = FakeGit(master_sha="m0" * 20, master_tree="tree123")
        merge_counter = [0]

        def bump_master(num: int, sha: str) -> None:
            merge_counter[0] += 1
            git.master_sha = f"m{merge_counter[0]}" * 20

        gh = FakeGitHub(
            prs={1: pr1, 2: pr2, 3: pr3_stacked},
            branch_shas={"feat-1": pr1.head_sha, "feat-2": pr2.head_sha},
            closing_issues={1: [100], 2: [200]},
            merge_behavior={2: [(False, "Base branch was modified. Review and try the merge again."), (True, "")]},
            on_merge_callback=bump_master,
        )
        batch = [
            mq.BatchEntry(1, pr1.head_sha, "feat-1", "MERGE"),
            mq.BatchEntry(2, pr2.head_sha, "feat-2", "SQUASH"),
        ]
        outcome = mq.run_land(
            gh=gh,
            git=git,
            action="test",
            base_sha="m0" * 20,
            expected_tree_sha="tree123",
            batch=batch,
            rust_result="success",
            android_result="skipped",
            queue_tests_result="skipped",
            more_waiting=False,
            sleep_fn=lambda _: None,
        )
        self.assertEqual(outcome, "merged")
        self.assertEqual(gh.merged_prs, [(1, pr1.head_sha, "MERGE"), (2, pr2.head_sha, "SQUASH")])
        # Verify PR #2's status was only marked green AFTER PR #1 merged.
        self.assertLess(
            gh.action_log.index("merge:1"),
            gh.action_log.index(f"status:{pr2.head_sha}:success"),
        )
        # Verify stacked PR #3 was retargeted BEFORE feat-1 was deleted.
        self.assertLess(
            gh.action_log.index("retarget:3->master"),
            gh.action_log.index("delete:feat-1"),
        )
        self.assertEqual(gh.closed_issues, [100, 200])
        self.assertEqual(gh.dispatched, [("ci.yml", "master", None)])

    def test_failed_checks_do_not_eject_a_replacement_commit(self) -> None:
        pr = make_pr(1)
        gh = FakeGitHub(prs={1: pr})
        git = FakeGit()

        outcome = mq.run_land(
            gh=gh,
            git=git,
            action="test",
            base_sha=git.master_sha,
            expected_tree_sha=git.master_tree,
            batch=[mq.BatchEntry(1, "a" * 40, pr.head_ref)],
            rust_result="failure",
            android_result="success",
            queue_tests_result="skipped",
            more_waiting=False,
        )
        self.assertEqual(outcome, "withdrawn")
        self.assertEqual(gh.disabled_auto_merge, [])
        self.assertEqual(gh.comments, [])

    def test_refused_merge_does_not_eject_a_replacement_commit(self) -> None:
        pr = make_pr(1)
        gh = FakeGitHub(prs={1: pr}, merge_behavior={1: [(False, "Head branch was modified.")]})
        git = FakeGit()

        def push_on_green(sha: str, state: str, desc: str) -> None:
            if state == "success":
                gh.prs[1] = make_pr(1, head_sha="a" * 40)

        gh.on_status_callback = push_on_green

        outcome = mq.run_land(
            gh=gh,
            git=git,
            action="fast_merge",
            base_sha=git.master_sha,
            expected_tree_sha=git.master_tree,
            batch=[mq.BatchEntry(1, pr.head_sha, pr.head_ref)],
            rust_result="skipped",
            android_result="skipped",
            queue_tests_result="skipped",
            more_waiting=False,
        )
        self.assertEqual(outcome, "withdrawn")
        self.assertEqual(gh.disabled_auto_merge, [])
        self.assertEqual(gh.comments, [])

    def test_land_respects_withdrawal_while_an_earlier_pr_merges(self) -> None:
        prs = [make_pr(number) for number in (1, 2, 3)]
        gh = FakeGitHub(
            prs={pr.number: pr for pr in prs},
            on_merge_callback=lambda number, sha: gh.disable_auto_merge(2),
        )
        git = FakeGit()

        outcome = mq.run_land(
            gh=gh,
            git=git,
            action="test",
            base_sha=git.master_sha,
            expected_tree_sha=git.master_tree,
            batch=[mq.BatchEntry(pr.number, pr.head_sha, pr.head_ref) for pr in prs],
            rust_result="success",
            android_result="success",
            queue_tests_result="skipped",
            more_waiting=False,
        )
        self.assertEqual(outcome, "withdrawn")
        self.assertEqual([number for number, _, _ in gh.merged_prs], [1])
        self.assertNotIn(f"status:{prs[1].head_sha}:success", gh.action_log)
        self.assertEqual(gh.action_log[-2:], [f"status:{prs[1].head_sha}:failure", f"status:{prs[2].head_sha}:pending"])
        self.assertEqual(gh.dispatched, [("ci.yml", "master", None), ("merge-queue.yml", "master", None)])

    def test_land_handles_native_auto_merge_winning_race_without_duplicate_master_ci(self) -> None:
        pr1 = make_pr(1, head_ref="feat-1")
        git = FakeGit(master_sha="m0" * 20, master_tree="tree123")
        new_master = "m1" * 20

        gh = FakeGitHub(
            prs={1: pr1},
            push_ci_runs={new_master: [{"id": 55, "status": "queued"}]},
            merge_behavior={1: [(False, "Pull Request is not mergeable")]},
        )

        # Simulate GitHub native auto-merge immediately merging PR #1 when `merge-queue` turns green.
        def auto_merge_on_green(sha: str, state: str, desc: str) -> None:
            if sha == pr1.head_sha and state == "success":
                gh.prs[1] = mq.PullRequest(**{**pr1.__dict__, "state": "closed", "merged": True})
                git.master_sha = new_master

        gh.on_status_callback = auto_merge_on_green

        outcome = mq.run_land(
            gh=gh,
            git=git,
            action="fast_merge",
            base_sha="m0" * 20,
            expected_tree_sha="tree123",
            batch=[mq.BatchEntry(1, pr1.head_sha, "feat-1", "MERGE")],
            rust_result="skipped",
            android_result="skipped",
            queue_tests_result="skipped",
            more_waiting=False,
            sleep_fn=lambda _: None,
        )
        self.assertEqual(outcome, "merged")
        self.assertEqual(gh.disabled_auto_merge, [])
        # Push CI run already exists on master -> no redundant workflow_dispatch.
        self.assertEqual(gh.dispatched, [])

    def test_land_bisects_failed_batch_and_ejects_single_with_log(self) -> None:
        pr1 = make_pr(1)
        pr2 = make_pr(2)
        pr3 = make_pr(3)
        gh = FakeGitHub(prs={1: pr1, 2: pr2, 3: pr3})
        git = FakeGit()
        batch = [mq.BatchEntry(p.number, p.head_sha, p.head_ref) for p in (pr1, pr2, pr3)]

        outcome = mq.run_land(
            gh=gh,
            git=git,
            action="test",
            base_sha=git.master_sha,
            expected_tree_sha=git.master_tree,
            batch=batch,
            rust_result="failure",
            android_result="success",
            queue_tests_result="skipped",
            more_waiting=False,
        )
        self.assertEqual(outcome, "bisecting")
        self.assertEqual(gh.disabled_auto_merge, [])
        self.assertEqual(
            gh.dispatched,
            [("merge-queue.yml", "master", {"bisect_prs": "1,2", "bisect_next": "3"})],
        )

        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "rust-tail.txt").write_text("error[E0308]: mismatched types\n", encoding="utf-8")
            gh2 = FakeGitHub(prs={1: pr1, 2: pr2})
            outcome2 = mq.run_land(
                gh=gh2,
                git=git,
                action="test",
                base_sha=git.master_sha,
                expected_tree_sha=git.master_tree,
                batch=[mq.BatchEntry(1, pr1.head_sha, pr1.head_ref)],
                rust_result="failure",
                android_result="skipped",
                queue_tests_result="skipped",
                more_waiting=False,
                bisect_next_raw="2",
                logs_dir=tmp,
            )
            self.assertEqual(outcome2, "ejected")
            self.assertEqual(gh2.disabled_auto_merge, [1])
            self.assertIn("mismatched types", gh2.comments[0][1])
            self.assertEqual(gh2.dispatched, [("merge-queue.yml", "master", {"bisect_prs": "2"})])

    def test_land_requeues_when_master_moved_or_auto_merge_disabled(self) -> None:
        pr1 = make_pr(1)
        gh = FakeGitHub(prs={1: pr1})
        git = FakeGit(master_sha="newmaster" + "0" * 31)
        out = mq.run_land(
            gh=gh,
            git=git,
            action="test",
            base_sha="oldmaster" + "0" * 31,
            expected_tree_sha=git.master_tree,
            batch=[mq.BatchEntry(1, pr1.head_sha, pr1.head_ref)],
            rust_result="success",
            android_result="skipped",
            queue_tests_result="skipped",
            more_waiting=False,
        )
        self.assertEqual(out, "master_moved")
        self.assertEqual(gh.merged_prs, [])
        self.assertEqual(gh.dispatched, [("merge-queue.yml", "master", None)])

        pr_disabled = make_pr(1, auto_merge_enabled_at=None)
        gh2 = FakeGitHub(prs={1: pr_disabled})
        git2 = FakeGit(master_sha="same" + "0" * 36)
        out2 = mq.run_land(
            gh=gh2,
            git=git2,
            action="test",
            base_sha=git2.master_sha,
            expected_tree_sha=git2.master_tree,
            batch=[mq.BatchEntry(1, pr_disabled.head_sha, pr_disabled.head_ref)],
            rust_result="success",
            android_result="skipped",
            queue_tests_result="skipped",
            more_waiting=False,
        )
        self.assertEqual(out2, "withdrawn")
        self.assertEqual(gh2.merged_prs, [])


class GhCliClientTest(unittest.TestCase):
    def test_disable_auto_merge_failure_logs_warning(self) -> None:
        gh = mq.GhCliClient(repo="owner/repo", run_url="https://example.test/runs/1")
        failed = subprocess.CompletedProcess(
            args=[], returncode=1, stdout="", stderr="HTTP 403: Resource not accessible by integration"
        )
        out = io.StringIO()
        with mock.patch.object(mq.subprocess, "run", return_value=failed), redirect_stdout(out):
            gh.disable_auto_merge(7)
        self.assertIn("::warning::", out.getvalue())
        self.assertIn("#7", out.getvalue())
        self.assertIn("HTTP 403", out.getvalue())


class RealGitIntegrationTest(unittest.TestCase):
    def _git(self, cwd: Path, *args: str) -> str:
        proc = subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True)
        return proc.stdout.strip()

    def test_plan_and_prepare_tree_with_real_git_repo(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            root = Path(tmpdir)
            origin = root / "origin.git"
            work = root / "work"
            check_clone = root / "check"

            self._git(root, "init", "--bare", "--initial-branch=master", str(origin))
            self._git(root, "clone", str(origin), str(work))
            self._git(work, "config", "user.name", "tester")
            self._git(work, "config", "user.email", "tester@example.com")

            (work / "crates").mkdir()
            (work / "android").mkdir()
            (work / "crates" / "a.rs").write_text("fn a() {}\n", encoding="utf-8")
            (work / "android" / "H.kt").write_text("class H\n", encoding="utf-8")
            self._git(work, "add", ".")
            self._git(work, "commit", "-m", "init")
            self._git(work, "push", "origin", "master")
            base_m0 = self._git(work, "rev-parse", "HEAD")

            self._git(work, "checkout", "-b", "pr-10", base_m0)
            (work / "crates" / "b.rs").write_text("fn b() {}\n", encoding="utf-8")
            self._git(work, "add", ".")
            self._git(work, "commit", "-m", "pr 10")
            sha10 = self._git(work, "rev-parse", "HEAD")
            self._git(work, "push", "origin", f"{sha10}:refs/pull/10/head")

            self._git(work, "checkout", "-b", "pr-11", base_m0)
            (work / "android" / "K.kt").write_text("class K\n", encoding="utf-8")
            self._git(work, "add", ".")
            self._git(work, "commit", "-m", "pr 11")
            sha11 = self._git(work, "rev-parse", "HEAD")
            self._git(work, "push", "origin", f"{sha11}:refs/pull/11/head")

            self._git(work, "checkout", "master")
            (work / "README.md").write_text("# hello\n", encoding="utf-8")
            self._git(work, "add", ".")
            self._git(work, "commit", "-m", "advance master")
            self._git(work, "push", "origin", "master")

            pr10 = make_pr(10, head_ref="pr-10", head_sha=sha10, auto_merge_enabled_at="2026-12-09T10:00:00Z")
            pr11 = make_pr(11, head_ref="pr-11", head_sha=sha11, auto_merge_enabled_at="2026-12-09T10:01:00Z")
            gh = FakeGitHub(prs={10: pr10, 11: pr11})
            plan_out = mq.run_plan(gh, mq.RealGitClient(cwd=str(work)))

            self.assertEqual(plan_out["action"], "test")
            self.assertEqual(plan_out["run_rust"], "true")
            self.assertEqual(plan_out["run_android"], "true")
            self.assertEqual(plan_out["run_queue_tests"], "false")
            batch = mq._parse_batch_json(plan_out["batch_json"])
            self.assertEqual([e.number for e in batch], [10, 11])

            self._git(root, "clone", str(origin), str(check_clone))
            mq.run_prepare_tree(
                git=mq.RealGitClient(cwd=str(check_clone)),
                base_sha=plan_out["base_sha"],
                expected_tree_sha=plan_out["tree_sha"],
                batch=batch,
            )
            self.assertTrue((check_clone / "crates" / "b.rs").exists())
            self.assertTrue((check_clone / "android" / "K.kt").exists())
            self.assertTrue((check_clone / "README.md").exists())


if __name__ == "__main__":
    unittest.main()
