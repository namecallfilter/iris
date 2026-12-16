#!/usr/bin/env python3
"""In-repo merge queue for gpui-native driven by GitHub native Auto-Merge.

Subcommands:
  plan          Inspect open PRs with auto-merge enabled, handle conflicts/dependencies/PR CI,
                and emit a batch (or fast-path) execution plan for workflow outputs.
  prepare-tree  Reconstruct the exact planned merge tree inside read-only check jobs.
  land          Mark verified PRs green and merge a batch in order, bisect a failed multi-PR
                batch, or eject a failing single PR, then clean up and continue.
"""

from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass
from datetime import datetime, timezone
import hashlib
import heapq
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from typing import Any, Protocol
from urllib.parse import quote

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from changed_checks import CheckPlan, classify_git_diff  # noqa: E402

STATUS_CONTEXT = "merge-queue"
MAX_BATCH_SIZE = 5
CI_WORKFLOW_FILE = "ci.yml"
QUEUE_WORKFLOW_FILE = "merge-queue.yml"
REQUIRED_PR_CHECKS = ("rust", "android")
OPTIONAL_PR_CHECKS = ("queue-tests",)
FRESH_PUSH_GRACE_SECONDS = 90
MERGE_RETRY_ATTEMPTS = 3
MERGE_RETRY_DELAY_SECONDS = 3
EJECT_MARKER_PREFIX = "<!-- merge-queue-eject"

HTML_COMMENT_RE = re.compile(r"<!--.*?-->", re.DOTALL)
DEPENDS_ON_LINE_RE = re.compile(r"(?im)^\s*depends-on\s*:\s*(.+)$")
PR_REF_RE = re.compile(r"#(\d+)")

MERGE_METHOD_FLAGS = {
    "MERGE": "--merge",
    "SQUASH": "--squash",
    "REBASE": "--rebase",
}

OPEN_PRS_QUERY = """
query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, first: 100, after: $cursor) {
      pageInfo {
        hasNextPage
        endCursor
      }
      nodes {
        number
        title
        body
        isDraft
        state
        baseRefName
        headRefName
        headRefOid
        updatedAt
        headRepository {
          nameWithOwner
        }
        autoMergeRequest {
          enabledAt
          mergeMethod
        }
      }
    }
  }
}
"""

SINGLE_PR_QUERY = """
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      number
      title
      body
      isDraft
      state
      baseRefName
      headRefName
      headRefOid
      updatedAt
      headRepository {
        nameWithOwner
      }
      autoMergeRequest {
        enabledAt
        mergeMethod
      }
    }
  }
}
"""


@dataclass(frozen=True)
class PullRequest:
    number: int
    title: str
    body: str
    draft: bool
    base_ref: str
    head_ref: str
    head_sha: str
    head_repo_full_name: str
    updated_at: str
    auto_merge_enabled_at: str | None = None
    auto_merge_method: str = "MERGE"
    state: str = "open"
    merged: bool = False

    @property
    def auto_merge_enabled(self) -> bool:
        return self.auto_merge_enabled_at is not None


@dataclass(frozen=True)
class BatchEntry:
    number: int
    head_sha: str
    branch: str
    merge_method: str = "MERGE"


@dataclass(frozen=True)
class CiEvaluation:
    state: str  # "passed" | "pending" | "failed"
    reason: str = ""


class GitHubApiError(RuntimeError):
    pass


class GitError(RuntimeError):
    pass


class GitHubClient(Protocol):
    repo: str
    run_url: str

    def list_open_prs(self) -> list[PullRequest]: ...
    def get_pr(self, number: int) -> PullRequest: ...
    def get_pr_ref_state(self, number: int) -> str: ...  # "open" | "merged" | "closed" | "invalid"
    def get_ci_runs_for_sha(self, sha: str, event: str = "pull_request") -> list[dict[str, Any]]: ...
    def get_run_jobs(self, run_id: int) -> list[dict[str, Any]]: ...
    def get_commit_timestamp(self, sha: str) -> datetime | None: ...
    def set_status(self, sha: str, state: str, description: str) -> None: ...
    def disable_auto_merge(self, number: int) -> None: ...
    def list_pr_comments(self, number: int) -> list[str]: ...
    def comment_pr(self, number: int, body: str) -> None: ...
    def merge_pr(self, number: int, head_sha: str, merge_method: str = "MERGE") -> tuple[bool, str]: ...
    def list_open_prs_by_base(self, base_branch: str) -> list[int]: ...
    def retarget_pr_base(self, number: int, new_base: str) -> None: ...
    def get_branch_sha(self, branch: str) -> str | None: ...
    def delete_branch(self, branch: str) -> None: ...
    def list_closing_issues(self, number: int) -> list[int]: ...
    def close_issue(self, number: int) -> None: ...
    def dispatch_workflow(self, workflow: str, ref: str, inputs: dict[str, str] | None = None) -> None: ...


class GitClient(Protocol):
    def configure_identity(self) -> None: ...
    def fetch_master(self) -> str: ...
    def fetch_pr_head(self, number: int) -> str: ...
    def fetch_sha(self, sha: str) -> None: ...
    def is_ancestor(self, ancestor: str, descendant: str) -> bool: ...
    def checkout_detached(self, ref: str) -> None: ...
    def try_merge_no_ff(self, ref: str) -> tuple[bool, list[str]]: ...
    def rev_parse(self, rev: str) -> str: ...
    def classify_diff(self, base_ref: str, head_ref: str) -> CheckPlan: ...


class RealGitClient:
    def __init__(self, cwd: str | None = None) -> None:
        self.cwd = cwd

    def _run(self, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
        proc = subprocess.run(
            ["git", *args],
            cwd=self.cwd,
            capture_output=True,
            text=True,
        )
        if check and proc.returncode != 0:
            raise GitError(f"git {' '.join(args)} failed: {proc.stderr.strip() or proc.stdout.strip()}")
        return proc

    def configure_identity(self) -> None:
        self._run("config", "user.name", "merge-queue")
        self._run("config", "user.email", "merge-queue@users.noreply.github.com")

    def fetch_master(self) -> str:
        self._run("fetch", "--quiet", "origin", "+refs/heads/master:refs/remotes/origin/master")
        return self.rev_parse("refs/remotes/origin/master")

    def fetch_pr_head(self, number: int) -> str:
        self._run("fetch", "--quiet", "origin", f"+refs/pull/{number}/head:refs/remotes/pull/{number}")
        return self.rev_parse(f"refs/remotes/pull/{number}")

    def fetch_sha(self, sha: str) -> None:
        if self._run("cat-file", "-e", f"{sha}^{{commit}}", check=False).returncode == 0:
            return
        self._run("fetch", "--quiet", "origin", sha)

    def is_ancestor(self, ancestor: str, descendant: str) -> bool:
        proc = self._run("merge-base", "--is-ancestor", ancestor, descendant, check=False)
        return proc.returncode == 0

    def checkout_detached(self, ref: str) -> None:
        self._run("checkout", "--quiet", "--force", "--detach", ref)

    def try_merge_no_ff(self, ref: str) -> tuple[bool, list[str]]:
        proc = self._run("merge", "--quiet", "--no-ff", "--no-edit", ref, check=False)
        if proc.returncode == 0:
            return True, []
        conflicts_proc = self._run("diff", "--name-only", "--diff-filter=U", check=False)
        conflicts = [line.strip() for line in conflicts_proc.stdout.splitlines() if line.strip()]
        self._run("merge", "--abort", check=False)
        return False, conflicts

    def rev_parse(self, rev: str) -> str:
        return self._run("rev-parse", rev).stdout.strip()

    def classify_diff(self, base_ref: str, head_ref: str) -> CheckPlan:
        return classify_git_diff(base_ref, head_ref, cwd=self.cwd)


class GhCliClient:
    def __init__(self, repo: str, run_url: str) -> None:
        self.repo = repo
        self.owner, self.name = repo.split("/", 1)
        self.run_url = run_url

    def _run_gh(self, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
        proc = subprocess.run(["gh", *args], capture_output=True, text=True)
        if check and proc.returncode != 0:
            raise GitHubApiError(
                f"gh {' '.join(args)} failed: {proc.stderr.strip() or proc.stdout.strip()}"
            )
        return proc

    def _api_json(self, endpoint: str, paginate: bool = False) -> Any:
        args = ["api", endpoint]
        if paginate:
            args.extend(["--paginate", "--slurp"])
        proc = self._run_gh(*args)
        data = json.loads(proc.stdout) if proc.stdout.strip() else []
        if paginate and isinstance(data, list):
            flattened: list[Any] = []
            for page in data:
                if isinstance(page, list):
                    flattened.extend(page)
                elif isinstance(page, dict):
                    flattened.append(page)
            return flattened
        return data

    def _graphql(self, query: str, variables: dict[str, Any]) -> dict[str, Any]:
        args = ["api", "graphql", "-f", f"query={query}"]
        for key, value in variables.items():
            if value is None:
                continue
            flag = "-F" if isinstance(value, (int, bool)) else "-f"
            args.extend([flag, f"{key}={value}"])
        proc = self._run_gh(*args)
        payload = json.loads(proc.stdout)
        if payload.get("errors"):
            raise GitHubApiError(f"GraphQL error: {payload['errors']}")
        return payload.get("data") or {}

    @staticmethod
    def _parse_graphql_pr(raw: dict[str, Any]) -> PullRequest:
        head_repo = raw.get("headRepository") or {}
        auto_merge = raw.get("autoMergeRequest")
        raw_state = str(raw.get("state") or "OPEN").upper()
        merged = raw_state == "MERGED"
        state = "open" if raw_state == "OPEN" else "closed"
        return PullRequest(
            number=int(raw["number"]),
            title=str(raw.get("title") or ""),
            body=str(raw.get("body") or ""),
            draft=bool(raw.get("isDraft", False)),
            base_ref=str(raw.get("baseRefName") or ""),
            head_ref=str(raw.get("headRefName") or ""),
            head_sha=str(raw.get("headRefOid") or ""),
            head_repo_full_name=str(head_repo.get("nameWithOwner") or ""),
            updated_at=str(raw.get("updatedAt") or ""),
            auto_merge_enabled_at=str(auto_merge["enabledAt"]) if isinstance(auto_merge, dict) and auto_merge.get("enabledAt") else None,
            auto_merge_method=str(auto_merge.get("mergeMethod") or "MERGE").upper() if isinstance(auto_merge, dict) else "MERGE",
            state=state,
            merged=merged,
        )

    def list_open_prs(self) -> list[PullRequest]:
        prs: list[PullRequest] = []
        cursor: str | None = None
        while True:
            data = self._graphql(
                OPEN_PRS_QUERY,
                {"owner": self.owner, "name": self.name, "cursor": cursor},
            )
            conn = (data.get("repository") or {}).get("pullRequests") or {}
            for node in conn.get("nodes") or []:
                if isinstance(node, dict):
                    prs.append(self._parse_graphql_pr(node))
            page_info = conn.get("pageInfo") or {}
            if not page_info.get("hasNextPage"):
                break
            cursor = page_info.get("endCursor")
        return prs

    def get_pr(self, number: int) -> PullRequest:
        data = self._graphql(
            SINGLE_PR_QUERY,
            {"owner": self.owner, "name": self.name, "number": number},
        )
        node = (data.get("repository") or {}).get("pullRequest")
        if not isinstance(node, dict):
            raise GitHubApiError(f"Pull request #{number} not found")
        return self._parse_graphql_pr(node)

    def get_pr_ref_state(self, number: int) -> str:
        proc = self._run_gh("api", f"repos/{self.repo}/pulls/{number}", check=False)
        if proc.returncode != 0:
            return "invalid"
        raw = json.loads(proc.stdout)
        if raw.get("merged"):
            return "merged"
        if raw.get("state") == "open":
            return "open"
        return "closed"

    def get_ci_runs_for_sha(self, sha: str, event: str = "pull_request") -> list[dict[str, Any]]:
        data = self._api_json(
            f"repos/{self.repo}/actions/workflows/{CI_WORKFLOW_FILE}/runs?head_sha={sha}&event={event}&per_page=20"
        )
        runs = data.get("workflow_runs", []) if isinstance(data, dict) else []
        return sorted(runs, key=lambda r: int(r.get("id", 0)), reverse=True)

    def get_run_jobs(self, run_id: int) -> list[dict[str, Any]]:
        pages = self._api_json(f"repos/{self.repo}/actions/runs/{run_id}/jobs?per_page=100", paginate=True)
        jobs: list[dict[str, Any]] = []
        for page in pages:
            if isinstance(page, dict) and isinstance(page.get("jobs"), list):
                jobs.extend(page["jobs"])
        return jobs

    def get_commit_timestamp(self, sha: str) -> datetime | None:
        proc = self._run_gh("api", f"repos/{self.repo}/commits/{sha}", check=False)
        if proc.returncode != 0:
            return None
        raw = json.loads(proc.stdout)
        date_str = (
            raw.get("commit", {}).get("committer", {}).get("date")
            or raw.get("commit", {}).get("author", {}).get("date")
        )
        if not date_str:
            return None
        return _parse_iso_timestamp(date_str)

    def set_status(self, sha: str, state: str, description: str) -> None:
        trimmed = description[:140]
        proc = self._run_gh(
            "api",
            "--silent",
            "--method",
            "POST",
            f"repos/{self.repo}/statuses/{sha}",
            "-f",
            f"context={STATUS_CONTEXT}",
            "-f",
            f"state={state}",
            "-f",
            f"description={trimmed}",
            "-f",
            f"target_url={self.run_url}",
            check=False,
        )
        if proc.returncode != 0:
            print(f"::warning::Failed to set {STATUS_CONTEXT} status on {sha}: {proc.stderr.strip()}")

    def disable_auto_merge(self, number: int) -> None:
        proc = self._run_gh("pr", "merge", str(number), "--disable-auto", check=False)
        if proc.returncode != 0:
            print(f"::warning::Failed to disable auto-merge on #{number}: {proc.stderr.strip()}")

    def list_pr_comments(self, number: int) -> list[str]:
        comments = self._api_json(f"repos/{self.repo}/issues/{number}/comments?per_page=100", paginate=True)
        return [str(comment.get("body") or "") for comment in comments]

    def comment_pr(self, number: int, body: str) -> None:
        self._run_gh("pr", "comment", str(number), "--body", body)

    def merge_pr(self, number: int, head_sha: str, merge_method: str = "MERGE") -> tuple[bool, str]:
        method_flag = MERGE_METHOD_FLAGS.get(merge_method.upper(), "--merge")
        proc = self._run_gh(
            "pr",
            "merge",
            str(number),
            method_flag,
            "--match-head-commit",
            head_sha,
            check=False,
        )
        output = (proc.stderr or proc.stdout).strip()
        return proc.returncode == 0, output

    def list_open_prs_by_base(self, base_branch: str) -> list[int]:
        encoded = quote(base_branch, safe="")
        raw_items = self._api_json(
            f"repos/{self.repo}/pulls?state=open&base={encoded}&per_page=100",
            paginate=True,
        )
        return [int(item["number"]) for item in raw_items]

    def retarget_pr_base(self, number: int, new_base: str) -> None:
        self._run_gh("pr", "edit", str(number), "--base", new_base)

    def get_branch_sha(self, branch: str) -> str | None:
        encoded = quote(branch, safe="/")
        proc = self._run_gh("api", f"repos/{self.repo}/git/ref/heads/{encoded}", check=False)
        if proc.returncode != 0:
            return None
        data = json.loads(proc.stdout)
        obj = data.get("object") if isinstance(data, dict) else None
        return str(obj["sha"]) if isinstance(obj, dict) and "sha" in obj else None

    def delete_branch(self, branch: str) -> None:
        encoded = quote(branch, safe="/")
        proc = self._run_gh("api", "--method", "DELETE", f"repos/{self.repo}/git/refs/heads/{encoded}", check=False)
        if proc.returncode != 0:
            print(f"::warning::Failed to delete branch {branch}: {proc.stderr.strip()}")

    def list_closing_issues(self, number: int) -> list[int]:
        proc = self._run_gh(
            "pr",
            "view",
            str(number),
            "--json",
            "closingIssuesReferences",
            check=False,
        )
        if proc.returncode != 0:
            return []
        data = json.loads(proc.stdout)
        refs = data.get("closingIssuesReferences") or []
        issues: list[int] = []
        for ref in refs:
            repo_info = ref.get("repository") or {}
            owner = (repo_info.get("owner") or {}).get("login", "")
            name = repo_info.get("name", "")
            if f"{owner}/{name}" == self.repo and ref.get("number") is not None:
                issues.append(int(ref["number"]))
        return issues

    def close_issue(self, number: int) -> None:
        proc = self._run_gh("issue", "close", str(number), check=False)
        if proc.returncode != 0:
            print(f"::warning::Could not close issue #{number}: {proc.stderr.strip()}")

    def dispatch_workflow(self, workflow: str, ref: str, inputs: dict[str, str] | None = None) -> None:
        args = ["workflow", "run", workflow, "--ref", ref]
        for key, value in (inputs or {}).items():
            args.extend(["-f", f"{key}={value}"])
        self._run_gh(*args)


def _parse_iso_timestamp(value: str) -> datetime | None:
    try:
        return datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return None


def parse_depends_on(body: str) -> list[int]:
    """Extract unique PR numbers from `Depends-On: #123` lines outside HTML comments."""
    cleaned = HTML_COMMENT_RE.sub("", body or "")
    deps: list[int] = []
    seen: set[int] = set()
    for match in DEPENDS_ON_LINE_RE.finditer(cleaned):
        for ref_match in PR_REF_RE.finditer(match.group(1)):
            num = int(ref_match.group(1))
            if num not in seen:
                seen.add(num)
                deps.append(num)
    return deps


def parse_pr_csv(raw: str) -> list[int]:
    result: list[int] = []
    seen: set[int] = set()
    for part in (raw or "").split(","):
        token = part.strip()
        if not token:
            continue
        num = int(token)
        if num not in seen:
            seen.add(num)
            result.append(num)
    return result


def format_pr_csv(numbers: list[int]) -> str:
    return ",".join(str(n) for n in numbers)


def split_bisect(batch: list[BatchEntry]) -> tuple[list[int], list[int]]:
    """Split a failed batch (>1 PR) into left (tested next) and right (tested if left passes)."""
    if len(batch) < 2:
        raise ValueError("Cannot bisect a batch with fewer than 2 PRs")
    mid = (len(batch) + 1) // 2
    left = [entry.number for entry in batch[:mid]]
    right = [entry.number for entry in batch[mid:]]
    return left, right


def evaluate_pr_ci(
    gh: GitHubClient,
    head_sha: str,
    now: datetime | None = None,
) -> CiEvaluation:
    """Check whether the latest `CI` workflow run on a PR head passed (`rust` + `android` + optional `queue-tests`)."""
    now = now or datetime.now(timezone.utc)
    ci_runs = gh.get_ci_runs_for_sha(head_sha)
    if not ci_runs:
        commit_time = gh.get_commit_timestamp(head_sha)
        if commit_time is not None and (now - commit_time).total_seconds() < FRESH_PUSH_GRACE_SECONDS:
            return CiEvaluation("pending", "Waiting for PR CI workflow to start")
        return CiEvaluation(
            "failed",
            f"no `CI` workflow run found for `{head_sha[:7]}`. Re-run CI or push a commit.",
        )

    latest_ci = ci_runs[0]
    if str(latest_ci.get("status") or "") != "completed":
        return CiEvaluation("pending", "Waiting for PR CI checks to finish")

    jobs = gh.get_run_jobs(int(latest_ci["id"]))
    latest_by_name: dict[str, dict[str, Any]] = {}
    for job in jobs:
        name = str(job.get("name") or "")
        if name not in REQUIRED_PR_CHECKS and name not in OPTIONAL_PR_CHECKS:
            continue
        prev = latest_by_name.get(name)
        if prev is None or int(job.get("id", 0)) > int(prev.get("id", 0)):
            latest_by_name[name] = job

    missing: list[str] = []
    for name in REQUIRED_PR_CHECKS:
        job = latest_by_name.get(name)
        if job is None:
            missing.append(name)
            continue
        if job.get("status") != "completed":
            return CiEvaluation("pending", f"Waiting for PR CI job `{name}` to finish")
        conclusion = str(job.get("conclusion") or "")
        if conclusion != "success":
            url = job.get("html_url") or ""
            return CiEvaluation(
                "failed",
                f"PR CI job `{name}` concluded `{conclusion}` ({url}).",
            )

    for name in OPTIONAL_PR_CHECKS:
        job = latest_by_name.get(name)
        if job is None:
            continue
        if job.get("status") != "completed":
            return CiEvaluation("pending", f"Waiting for PR CI job `{name}` to finish")
        conclusion = str(job.get("conclusion") or "")
        if conclusion not in ("success", "skipped"):
            url = job.get("html_url") or ""
            return CiEvaluation(
                "failed",
                f"PR CI job `{name}` concluded `{conclusion}` ({url}).",
            )

    if missing:
        conclusion = str(latest_ci.get("conclusion") or "unknown")
        url = latest_ci.get("html_url") or ""
        return CiEvaluation(
            "failed",
            f"PR CI workflow concluded `{conclusion}` without required jobs ({', '.join(missing)}) ({url}).",
        )

    conclusion = str(latest_ci.get("conclusion") or "")
    if conclusion != "success":
        url = latest_ci.get("html_url") or ""
        return CiEvaluation(
            "failed",
            f"PR CI workflow concluded `{conclusion}` ({url}).",
        )

    return CiEvaluation("passed")


def eject_pr(gh: GitHubClient, number: int, head_sha: str, reason: str) -> None:
    if head_sha:
        gh.set_status(head_sha, "failure", "Removed from merge queue: see PR comment")
    gh.disable_auto_merge(number)
    # A PR whose auto-merge could not be disabled is ejected again on every queue run.
    marker = f"{EJECT_MARKER_PREFIX} {head_sha} {hashlib.sha256(reason.encode()).hexdigest()[:12]} -->"
    last_ejection = next(
        (body for body in reversed(gh.list_pr_comments(number)) if EJECT_MARKER_PREFIX in body),
        "",
    )
    if marker in last_ejection:
        return
    gh.comment_pr(
        number,
        f"{marker}\nRemoved from the merge queue: {reason}\n\n"
        f"Fix the issue and re-enable auto-merge (`gh pr merge --auto --merge`) to re-queue. "
        f"Queue run: {gh.run_url}",
    )


def order_with_dependencies(
    candidates: dict[int, PullRequest],
    queue_timestamps: dict[int, str],
    open_deps: dict[int, list[int]],
) -> tuple[list[PullRequest], dict[int, str], list[int]]:
    """Order runnable PRs by FIFO `auto_merge_enabled_at` while honoring `Depends-On` edges.

    Returns:
      ordered: topologically valid PRs in FIFO priority order
      held:    {pr_number: wait_reason} for PRs blocked on an open non-runnable PR
      cycled:  PR numbers involved in or blocked by a dependency cycle
    """
    active = set(candidates.keys())
    held: dict[int, str] = {}

    changed = True
    while changed:
        changed = False
        for num in sorted(active):
            for dep in open_deps.get(num, []):
                if dep not in active:
                    active.remove(num)
                    held[num] = f"Waiting on #{dep} to merge first"
                    changed = True
                    break

    in_degree: dict[int, int] = {num: 0 for num in active}
    dependents: dict[int, list[int]] = {num: [] for num in active}
    for num in active:
        for dep in open_deps.get(num, []):
            if dep in active:
                in_degree[num] += 1
                dependents[dep].append(num)

    heap: list[tuple[str, int]] = [
        (queue_timestamps[num], num) for num in active if in_degree[num] == 0
    ]
    heapq.heapify(heap)

    ordered: list[PullRequest] = []
    while heap:
        _, num = heapq.heappop(heap)
        ordered.append(candidates[num])
        for child in dependents[num]:
            in_degree[child] -= 1
            if in_degree[child] == 0:
                heapq.heappush(heap, (queue_timestamps[child], child))

    ordered_set = {pr.number for pr in ordered}
    cycled = sorted(num for num in active if num not in ordered_set)
    return ordered, held, cycled


def run_plan(
    gh: GitHubClient,
    git: GitClient,
    bisect_prs_raw: str = "",
    bisect_next_raw: str = "",
    now: datetime | None = None,
) -> dict[str, str]:
    git.configure_identity()
    open_prs = gh.list_open_prs()
    queued_prs = [pr for pr in open_prs if pr.auto_merge_enabled]

    noop_outputs = {
        "action": "noop",
        "base_sha": "",
        "tree_sha": "",
        "batch_json": "[]",
        "run_rust": "false",
        "run_android": "false",
        "run_queue_tests": "false",
        "more_waiting": "false",
        "bisect_next": "",
    }
    if not queued_prs:
        return noop_outputs

    base_sha = git.fetch_master()
    short_base = base_sha[:7]
    open_by_head_branch = {
        pr.head_ref: pr.number
        for pr in open_prs
        if pr.head_repo_full_name == gh.repo and pr.head_ref
    }
    open_pr_numbers = {pr.number for pr in open_prs}

    # Stage 1: basic eligibility (draft, fork, base branch, Depends-On validity).
    eligible: dict[int, PullRequest] = {}
    open_deps: dict[int, list[int]] = {}
    dep_state_cache: dict[int, str] = {}

    for pr in queued_prs:
        if pr.draft:
            eject_pr(gh, pr.number, pr.head_sha, "it is still a draft.")
            continue
        if pr.head_repo_full_name != gh.repo:
            eject_pr(
                gh,
                pr.number,
                pr.head_sha,
                "it comes from a fork. Merge fork pull requests manually after review.",
            )
            continue
        if pr.base_ref != "master":
            owner_pr = open_by_head_branch.get(pr.base_ref)
            if owner_pr is not None:
                gh.set_status(
                    pr.head_sha,
                    "pending",
                    f"Waiting for base branch `{pr.base_ref}` (#{owner_pr}) to merge",
                )
            else:
                eject_pr(gh, pr.number, pr.head_sha, f"it targets `{pr.base_ref}`, not `master`.")
            continue

        deps = parse_depends_on(pr.body)
        if pr.number in deps:
            eject_pr(gh, pr.number, pr.head_sha, f"it declares a self-dependency (`Depends-On: #{pr.number}`).")
            continue

        pr_open_deps: list[int] = []
        dep_failed = False
        for dep in deps:
            if dep in open_pr_numbers:
                state = "open"
            else:
                if dep not in dep_state_cache:
                    dep_state_cache[dep] = gh.get_pr_ref_state(dep)
                state = dep_state_cache[dep]

            if state == "merged":
                continue
            if state == "open":
                pr_open_deps.append(dep)
                continue
            if state == "closed":
                eject_pr(gh, pr.number, pr.head_sha, f"it depends on #{dep}, which was closed without merging.")
            else:
                eject_pr(gh, pr.number, pr.head_sha, f"it depends on #{dep}, which is not a valid pull request.")
            dep_failed = True
            break

        if dep_failed:
            continue

        eligible[pr.number] = pr
        open_deps[pr.number] = pr_open_deps

    if not eligible:
        return noop_outputs

    # Stage 2: fetch head commits, detect direct conflicts with master BEFORE PR CI check,
    # then check PR CI status (non-blocking).
    runnable: dict[int, PullRequest] = {}
    queue_timestamps: dict[int, str] = {}

    for pr in eligible.values():
        fetched_head = git.fetch_pr_head(pr.number)
        pr_with_head = PullRequest(
            number=pr.number,
            title=pr.title,
            body=pr.body,
            draft=pr.draft,
            base_ref=pr.base_ref,
            head_ref=pr.head_ref,
            head_sha=fetched_head,
            head_repo_full_name=pr.head_repo_full_name,
            updated_at=pr.updated_at,
            auto_merge_enabled_at=pr.auto_merge_enabled_at,
            auto_merge_method=pr.auto_merge_method,
            state=pr.state,
            merged=pr.merged,
        )

        # Check conflict against current master first because GitHub skips PR CI on conflicting PRs.
        git.checkout_detached(base_sha)
        merged_ok, conflicts = git.try_merge_no_ff(fetched_head)
        if not merged_ok:
            conflict_list = "\n".join(conflicts) if conflicts else "(merge failed without file list)"
            eject_pr(
                gh,
                pr.number,
                fetched_head,
                f"it conflicts with `master` ({short_base}) in:\n\n```\n{conflict_list}\n```",
            )
            continue

        ci_eval = evaluate_pr_ci(gh, fetched_head, now=now)
        if ci_eval.state == "pending":
            gh.set_status(fetched_head, "pending", ci_eval.reason)
            continue
        if ci_eval.state == "failed":
            eject_pr(gh, pr.number, fetched_head, ci_eval.reason)
            continue

        runnable[pr.number] = pr_with_head
        queue_timestamps[pr.number] = pr.auto_merge_enabled_at or pr.updated_at

    if not runnable:
        return noop_outputs

    # Stage 3: dependency-aware FIFO ordering.
    ordered, held, cycled = order_with_dependencies(runnable, queue_timestamps, open_deps)
    for num, wait_reason in held.items():
        gh.set_status(runnable[num].head_sha, "pending", wait_reason)
    for num in cycled:
        eject_pr(gh, num, runnable[num].head_sha, "it is part of a `Depends-On` dependency cycle.")

    if not ordered:
        return noop_outputs

    # Stage 4: apply bisection narrowing if requested, otherwise check fast-path & build batch.
    bisect_prs = parse_pr_csv(bisect_prs_raw)
    bisect_next = parse_pr_csv(bisect_next_raw)

    is_bisect_run = False
    if bisect_prs:
        allowed = set(bisect_prs)
        narrowed: list[PullRequest] = []
        included: set[int] = set()
        for pr in ordered:
            if pr.number not in allowed:
                continue
            if any(dep not in included for dep in open_deps.get(pr.number, [])):
                continue
            narrowed.append(pr)
            included.add(pr.number)
        if narrowed:
            candidates = narrowed
            is_bisect_run = True
        else:
            candidates = ordered
            bisect_next = []
    else:
        candidates = ordered

    # Fast path: leading PR already includes current origin/master, CI passed on its head,
    # and it does not modify CI/check scripts.
    first = candidates[0]
    if not is_bisect_run and git.is_ancestor(base_sha, first.head_sha):
        first_plan = git.classify_diff(base_sha, first.head_sha)
        if not first_plan.affects_ci:
            tree_sha = git.rev_parse(f"{first.head_sha}^{{tree}}")
            entry = BatchEntry(
                number=first.number,
                head_sha=first.head_sha,
                branch=first.head_ref,
                merge_method=first.auto_merge_method,
            )
            gh.set_status(
                first.head_sha,
                "pending",
                f"Fast-path merge into master ({short_base})",
            )
            return {
                "action": "fast_merge",
                "base_sha": base_sha,
                "tree_sha": tree_sha,
                "batch_json": json.dumps([asdict(entry)]),
                "run_rust": "false",
                "run_android": "false",
                "run_queue_tests": "false",
                "more_waiting": "true" if len(ordered) > 1 else "false",
                "bisect_next": format_pr_csv(bisect_next),
            }

    # Build a clean non-conflicting batch of up to MAX_BATCH_SIZE PRs.
    git.checkout_detached(base_sha)
    selected: list[BatchEntry] = []
    selected_nums: set[int] = set()
    skipped_nums: set[int] = set()

    for pr in candidates[:MAX_BATCH_SIZE]:
        if any(dep in skipped_nums for dep in open_deps.get(pr.number, [])):
            skipped_nums.add(pr.number)
            continue

        merged_ok, conflicts = git.try_merge_no_ff(pr.head_sha)
        if not merged_ok:
            if not selected:
                conflict_list = "\n".join(conflicts) if conflicts else "(merge failed)"
                eject_pr(
                    gh,
                    pr.number,
                    pr.head_sha,
                    f"it conflicts with `master` ({short_base}) in:\n\n```\n{conflict_list}\n```",
                )
                continue
            skipped_nums.add(pr.number)
            continue

        selected.append(
            BatchEntry(
                number=pr.number,
                head_sha=pr.head_sha,
                branch=pr.head_ref,
                merge_method=pr.auto_merge_method,
            )
        )
        selected_nums.add(pr.number)

    if not selected:
        return noop_outputs

    tree_sha = git.rev_parse("HEAD^{tree}")
    check_plan = git.classify_diff(base_sha, "HEAD")
    needs_checks = check_plan.run_rust or check_plan.run_android or check_plan.run_queue_tests
    action = "test" if needs_checks else "fast_merge"
    more_waiting = len(selected_nums) < len(ordered)

    if len(selected) == 1:
        desc = (
            f"Testing merge with master ({short_base})"
            if needs_checks
            else f"Merging docs/metadata change into master ({short_base})"
        )
    else:
        nums_str = ", ".join(f"#{e.number}" for e in selected)
        desc = f"Testing batch ({nums_str}) with master ({short_base})"
    for entry in selected:
        gh.set_status(entry.head_sha, "pending", desc)

    return {
        "action": action,
        "base_sha": base_sha,
        "tree_sha": tree_sha,
        "batch_json": json.dumps([asdict(e) for e in selected]),
        "run_rust": "true" if check_plan.run_rust else "false",
        "run_android": "true" if check_plan.run_android else "false",
        "run_queue_tests": "true" if check_plan.run_queue_tests else "false",
        "more_waiting": "true" if more_waiting else "false",
        "bisect_next": format_pr_csv(bisect_next),
    }


def run_prepare_tree(
    git: GitClient,
    base_sha: str,
    expected_tree_sha: str,
    batch: list[BatchEntry],
) -> None:
    git.configure_identity()
    git.fetch_sha(base_sha)
    git.checkout_detached(base_sha)

    for entry in batch:
        fetched = git.fetch_pr_head(entry.number)
        if fetched != entry.head_sha:
            git.fetch_sha(entry.head_sha)
        merged_ok, conflicts = git.try_merge_no_ff(entry.head_sha)
        if not merged_ok:
            raise GitError(
                f"Unexpected conflict merging #{entry.number} ({entry.head_sha}) during check setup: {conflicts}"
            )

    actual_tree = git.rev_parse("HEAD^{tree}")
    if actual_tree != expected_tree_sha:
        raise GitError(
            f"Reconstructed tree {actual_tree} does not match planned tree {expected_tree_sha}"
        )


def _read_failure_logs(logs_dir: str | None) -> str:
    if not logs_dir:
        return ""
    root = Path(logs_dir)
    if not root.exists():
        return ""
    sections: list[str] = []
    for label, filename in (
        ("rust", "rust-tail.txt"),
        ("android", "android-tail.txt"),
        ("queue-tests", "queue-tests-tail.txt"),
    ):
        matches = list(root.rglob(filename))
        if not matches:
            continue
        content = matches[0].read_text(encoding="utf-8", errors="replace").strip()
        if content:
            sections.append(f"**{label}** (last lines):\n\n```\n{content}\n```")
    return "\n\n".join(sections)


def _has_other_queued_prs(gh: GitHubClient, exclude: set[int]) -> bool:
    return any(pr.auto_merge_enabled and pr.number not in exclude for pr in gh.list_open_prs())


def _post_merge_cleanup(gh: GitHubClient, entry: BatchEntry) -> None:
    # Retarget stacked PRs BEFORE deleting the head branch so GitHub does not auto-close them.
    branch_sha = gh.get_branch_sha(entry.branch)
    if branch_sha == entry.head_sha:
        stacked = gh.list_open_prs_by_base(entry.branch)
        for child_pr in stacked:
            gh.retarget_pr_base(child_pr, "master")
        gh.delete_branch(entry.branch)

    # Merges made with GITHUB_TOKEN do not auto-close linked issues.
    for issue in gh.list_closing_issues(entry.number):
        gh.close_issue(issue)


def _ensure_master_ci(gh: GitHubClient, master_sha: str) -> None:
    # Native auto-merge triggers `on: push` for master, while GITHUB_TOKEN merges do not.
    if not gh.get_ci_runs_for_sha(master_sha, event="push"):
        gh.dispatch_workflow(CI_WORKFLOW_FILE, "master")


def _is_transient_merge_error(err: str) -> bool:
    lower = err.lower()
    return (
        "base branch was modified" in lower
        or "required status check" in lower
        or "not mergeable" in lower
        or "mergeability" in lower
    )


def _withdrawal_reason(entry: BatchEntry, pr: PullRequest) -> str | None:
    if pr.state != "open":
        return "closed"
    if pr.head_sha != entry.head_sha:
        return "head_changed"
    if pr.draft:
        return "draft"
    if pr.base_ref != "master":
        return "retargeted"
    if not pr.auto_merge_enabled:
        return "auto_merge_disabled"
    return None


def run_land(
    gh: GitHubClient,
    git: GitClient,
    action: str,
    base_sha: str,
    expected_tree_sha: str,
    batch: list[BatchEntry],
    rust_result: str,
    android_result: str,
    queue_tests_result: str,
    more_waiting: bool,
    bisect_next_raw: str = "",
    logs_dir: str | None = None,
    sleep_fn: Any = time.sleep,
) -> str:
    if action == "noop" or not batch:
        return "noop"

    bisect_next = parse_pr_csv(bisect_next_raw)
    short_base = base_sha[:7]

    def withdraw(remaining: list[BatchEntry], invalid: dict[int, str]) -> str:
        for entry in remaining:
            why = invalid.get(entry.number)
            if why in ("auto_merge_disabled", "draft", "retargeted"):
                gh.set_status(entry.head_sha, "failure", f"Withdrawn from merge queue ({why})")
            elif why is None:
                gh.set_status(entry.head_sha, "pending", "Batch membership changed; re-testing")

        if len(batch) > 1 or bisect_next or more_waiting or _has_other_queued_prs(gh, {e.number for e in batch}):
            inputs = {"bisect_prs": format_pr_csv(bisect_next)} if (len(batch) == 1 and bisect_next) else None
            gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master", inputs)
        return "withdrawn"

    # Before reading the check results, which say nothing about a commit pushed since the batch was planned.
    invalid = {
        entry.number: reason
        for entry in batch
        if (reason := _withdrawal_reason(entry, gh.get_pr(entry.number)))
    }
    if invalid:
        return withdraw(batch, invalid)

    if action == "test":
        job_results = {
            "rust": rust_result,
            "android": android_result,
            "queue-tests": queue_tests_result,
        }
        if any(res == "cancelled" for res in job_results.values()):
            for entry in batch:
                gh.set_status(entry.head_sha, "failure", "Merge queue run was cancelled")
            return "cancelled"

        failed_jobs = [name for name, res in job_results.items() if res not in ("success", "skipped", "")]
        if failed_jobs:
            if len(batch) == 1:
                entry = batch[0]
                tail = _read_failure_logs(logs_dir)
                failed_list = ", ".join(f"`{name}`" for name in failed_jobs)
                reason = f"checks failed ({failed_list}) on its merge with `master` ({short_base})."
                if tail:
                    reason = f"{reason}\n\n{tail}"
                eject_pr(gh, entry.number, entry.head_sha, reason)
                if bisect_next:
                    gh.dispatch_workflow(
                        QUEUE_WORKFLOW_FILE,
                        "master",
                        {"bisect_prs": format_pr_csv(bisect_next)},
                    )
                elif more_waiting or _has_other_queued_prs(gh, {entry.number}):
                    gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master")
                return "ejected"

            left, right = split_bisect(batch)
            left_str = ", ".join(f"#{n}" for n in left)
            for entry in batch:
                gh.set_status(
                    entry.head_sha,
                    "pending",
                    f"Batch failed; bisecting ({left_str}) to isolate failing PR",
                )
            gh.dispatch_workflow(
                QUEUE_WORKFLOW_FILE,
                "master",
                {
                    "bisect_prs": format_pr_csv(left),
                    "bisect_next": format_pr_csv(right),
                },
            )
            return "bisecting"

    # Checks passed (or fast_merge): verify master did not move externally.
    current_master = git.fetch_master()
    if current_master != base_sha:
        for entry in batch:
            gh.set_status(
                entry.head_sha,
                "pending",
                "master updated during checks; re-testing",
            )
        gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master")
        return "master_moved"

    # Release `merge-queue` status and merge PRs strictly one by one in tested order.
    expected_master = base_sha
    merged_entries: list[BatchEntry] = []

    for idx, entry in enumerate(batch):
        if idx > 0:
            latest_master = git.fetch_master()
            if latest_master != expected_master:
                _ensure_master_ci(gh, latest_master)
                for remaining in batch[idx:]:
                    gh.set_status(remaining.head_sha, "pending", "master updated mid-batch; re-testing")
                gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master")
                return "master_moved"

            if reason := _withdrawal_reason(entry, gh.get_pr(entry.number)):
                _ensure_master_ci(gh, latest_master)
                return withdraw(batch[idx:], {entry.number: reason})

        # Mark this PR green ONLY right when it is its turn to merge, keeping later PRs in
        # the batch blocked on `merge-queue = pending` so GitHub auto-merge cannot reorder them.
        gh.set_status(entry.head_sha, "success", "Verified by merge queue")

        merged_ok = False
        last_err = ""
        for attempt in range(MERGE_RETRY_ATTEMPTS):
            merged_ok, last_err = gh.merge_pr(entry.number, entry.head_sha, entry.merge_method)
            if merged_ok:
                break

            # GitHub's native auto-merge may have merged the PR right after `merge-queue` turned green.
            current_pr = gh.get_pr(entry.number)
            if current_pr.merged:
                merged_ok = True
                break

            if reason := _withdrawal_reason(entry, current_pr):
                if merged_entries:
                    _ensure_master_ci(gh, git.fetch_master())
                return withdraw(batch[idx:], {entry.number: reason})

            latest_master = git.fetch_master()
            if latest_master != expected_master:
                gh.set_status(entry.head_sha, "pending", "master updated mid-batch; re-testing")
                if merged_entries:
                    _ensure_master_ci(gh, latest_master)
                for remaining in batch[idx + 1 :]:
                    gh.set_status(remaining.head_sha, "pending", "master updated mid-batch; re-testing")
                gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master")
                return "master_moved"

            if _is_transient_merge_error(last_err) and attempt + 1 < MERGE_RETRY_ATTEMPTS:
                sleep_fn(MERGE_RETRY_DELAY_SECONDS)
                continue
            break

        if not merged_ok:
            eject_pr(
                gh,
                entry.number,
                entry.head_sha,
                f"the checks passed on its merge with `master` ({short_base}), but GitHub refused to merge it:\n\n"
                f"```\n{last_err[-1500:]}\n```",
            )
            if merged_entries:
                _ensure_master_ci(gh, git.fetch_master())
            remaining_nums = {e.number for e in batch[idx + 1 :]}
            if remaining_nums or bisect_next or more_waiting or _has_other_queued_prs(gh, {entry.number}):
                gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master")
            return "merge_refused"

        merged_entries.append(entry)
        expected_master = git.fetch_master()
        _post_merge_cleanup(gh, entry)

    actual_master_tree = git.rev_parse("refs/remotes/origin/master^{tree}")
    if expected_tree_sha and actual_master_tree != expected_tree_sha:
        print(
            f"::error::origin/master tree {actual_master_tree} differs from tested tree {expected_tree_sha}"
        )

    _ensure_master_ci(gh, expected_master)

    merged_nums = {e.number for e in merged_entries}
    if bisect_next:
        gh.dispatch_workflow(
            QUEUE_WORKFLOW_FILE,
            "master",
            {"bisect_prs": format_pr_csv(bisect_next)},
        )
    elif more_waiting or _has_other_queued_prs(gh, merged_nums):
        gh.dispatch_workflow(QUEUE_WORKFLOW_FILE, "master")

    return "merged"


def _write_github_outputs(outputs: dict[str, str], output_path: str) -> None:
    if not output_path:
        print(json.dumps(outputs, indent=2))
        return
    with Path(output_path).open("a", encoding="utf-8") as fh:
        for key, value in outputs.items():
            if "\n" in value:
                raise ValueError(f"Output {key!r} must be single-line")
            fh.write(f"{key}={value}\n")


def _parse_batch_json(raw: str) -> list[BatchEntry]:
    items = json.loads(raw or "[]")
    return [
        BatchEntry(
            number=int(item["number"]),
            head_sha=str(item["head_sha"]),
            branch=str(item["branch"]),
            merge_method=str(item.get("merge_method") or "MERGE"),
        )
        for item in items
    ]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="gpui-native merge queue")
    sub = parser.add_subparsers(dest="command", required=True)

    plan_cmd = sub.add_parser("plan")
    plan_cmd.add_argument("--bisect-prs", default="")
    plan_cmd.add_argument("--bisect-next", default="")
    plan_cmd.add_argument("--github-output", default=os.environ.get("GITHUB_OUTPUT", ""))

    prep_cmd = sub.add_parser("prepare-tree")
    prep_cmd.add_argument("--base-sha", required=True)
    prep_cmd.add_argument("--tree-sha", required=True)
    prep_cmd.add_argument("--batch-json", required=True)

    land_cmd = sub.add_parser("land")
    land_cmd.add_argument("--action", required=True)
    land_cmd.add_argument("--base-sha", required=True)
    land_cmd.add_argument("--tree-sha", required=True)
    land_cmd.add_argument("--batch-json", required=True)
    land_cmd.add_argument("--rust-result", default="")
    land_cmd.add_argument("--android-result", default="")
    land_cmd.add_argument("--queue-tests-result", default="")
    land_cmd.add_argument("--more-waiting", default="false")
    land_cmd.add_argument("--bisect-next", default="")
    land_cmd.add_argument("--logs-dir", default="")

    args = parser.parse_args(argv)
    git = RealGitClient()

    if args.command == "prepare-tree":
        run_prepare_tree(
            git=git,
            base_sha=args.base_sha,
            expected_tree_sha=args.tree_sha,
            batch=_parse_batch_json(args.batch_json),
        )
        return 0

    repo = os.environ["GITHUB_REPOSITORY"]
    server_url = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    run_id = os.environ.get("GITHUB_RUN_ID", "")
    run_url = f"{server_url}/{repo}/actions/runs/{run_id}" if run_id else f"{server_url}/{repo}/actions"
    gh = GhCliClient(repo=repo, run_url=run_url)

    if args.command == "plan":
        outputs = run_plan(
            gh=gh,
            git=git,
            bisect_prs_raw=args.bisect_prs,
            bisect_next_raw=args.bisect_next,
        )
        _write_github_outputs(outputs, args.github_output)
        return 0

    if args.command == "land":
        batch = _parse_batch_json(args.batch_json)
        try:
            outcome = run_land(
                gh=gh,
                git=git,
                action=args.action,
                base_sha=args.base_sha,
                expected_tree_sha=args.tree_sha,
                batch=batch,
                rust_result=args.rust_result,
                android_result=args.android_result,
                queue_tests_result=args.queue_tests_result,
                more_waiting=(args.more_waiting.lower() == "true"),
                bisect_next_raw=args.bisect_next,
                logs_dir=args.logs_dir or None,
            )
        except Exception:
            for entry in batch:
                try:
                    if gh.get_pr(entry.number).merged:
                        continue
                except Exception:
                    pass
                gh.set_status(entry.head_sha, "failure", "Merge queue stopped unexpectedly; see workflow run")
            raise
        print(f"land outcome: {outcome}")
        return 0

    return 1


if __name__ == "__main__":
    sys.exit(main())
