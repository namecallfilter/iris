# AGENTS.md

## Repo Layout

- `src/` — Rust application code (screens, state, Twitch GraphQL/HTTP client, chat, HLS logic, theme, navigation, storage), grouped by feature
- `app/` — Android packaging (`AndroidManifest.xml`, `build.gradle.kts`), instrumentation tests (`app/src/androidTest/`), and only unavoidable thin OS plugin glue (such as Media3 audio/PiP host bindings)
- `gpui-native` — consumed as published crates from crates.io (`gpui-native`, `gpui-native-video`, `gpui-native-webview`) and matching Maven Central artifacts (`io.github.namecallfilter.gpui:*`); keep crate and Maven versions matched so wire versions stay aligned, and fix framework bugs upstream in `namecallfilter/gpui-native`
- `.github/REVIEW.md` — code review policy (always read from `master`)

## App Boundaries & Security

- Keep all UI, state, networking, GraphQL, chat, caching, and HLS parsing/proxying in Rust under `src/`. Use the public `gpui` API (`gpui-native` with `components` and `material-symbols`), `gpui-native-video`, and `gpui-native-webview` (used for Twitch sign-in).
- Reuse the app's existing visual tokens and Material 3 patterns. Verify visible UI changes with a screenshot and cover loading, empty, and error states.
- Never commit or write credentials, OAuth tokens, integrity tokens, session cookies, private messages, or account data into source, logs, screenshots, or test fixtures. All automated Rust and DroidSim tests must run offline without a Twitch account.
- Keep each change strictly within its issue's acceptance criteria. Report unrelated findings separately via `new-issue.sh`. Never pass off stub or mock behavior as a completed feature.

## Local Verification Commands

Run the checks affected by your change from the repository root before marking a PR ready:

```bash
# Rust checks (matches .github/scripts/rust-checks.sh)
bash .github/scripts/rust-checks.sh
# Equivalent individual commands:
# cargo +nightly fmt --all -- --check
# cargo clippy --locked --all-targets -- -D warnings
# cargo clippy --locked --target aarch64-linux-android -- -D warnings -A clippy::missing_const_for_thread_local
# cargo test --locked

# Android checks (matches .github/scripts/android-checks.sh)
bash .github/scripts/android-checks.sh
# Equivalent individual command:
# ./gradlew :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest -Pabis=x86_64

# DroidSim E2E instrumentation tests (Linux x86_64 or WSL after building both APKs)
bash .github/scripts/e2e.sh
# On Windows:
# .\gradlew.bat :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest -Pabis=x86_64
# wsl.exe --exec bash .github/scripts/e2e.sh

# Full emulator / physical device instrumentation (required for playback, WebView login, PiP, audio, lifecycle, or API 29 quirks)
./gradlew :app:connectedDebugAndroidTest -Pabis=x86_64

# Queue and CI check-selection unit tests (when touching .github/)
python3 -m unittest discover -s .github/scripts -p 'test_*.py' -v
```

## Review Pushback & Scope Control

- **Author pushback rule:** Evaluate every review finding skeptically. Decline contrived edge cases, style preferences, or out-of-scope requests with a 1-line `Left as is: <reason>` note instead of blindly editing code.
- **Diff-bloat circuit breaker:** If addressing review findings would grow the PR diff by **>30%** or add **>200 LOC** of non-spec defensive code or tests, stop and decline the finding or escalate to the user.

## Branching, Stacking & Merging

- Default to small (~100–400 LOC), independent PRs off `origin/master` in short-lived worktrees.
- Never use branch prefixes (use `auth-webview-login`, not `feat/auth-webview-login`). Use conventional commits and PR titles, and never add AI attribution (`Generated with ...`, `Co-Authored-By`, etc.).
- Before opening or editing a PR, read `.github/pull_request_template.md`, fill out every section with one Risk Tier box checked, and paste real verification results. There is intentionally no `lint-pr` GitHub workflow — agents enforce the template themselves.
- Only stack PRs (max 2–3 deep) when a PR strictly depends on an unmerged PR. Put `Depends-On: #<pr>` on its own line in the dependent PR body so the merge queue enforces merge order. Use `Closes #<issue>` only on the PR that completes the issue.
- Merging uses the in-repo merge queue (`.github/workflows/merge-queue.yml` + `.github/scripts/merge_queue.py`) triggered by GitHub Auto-Merge: once review has converged, run `gh pr merge <pr> --auto --merge` (do not use a `ready` label; use `gh pr merge <pr> --disable-auto` to withdraw).
- Never bypass branch protection or push directly to `master` without explicit user authorization.

## Automated Reviews & Issue Management

- Delegate fresh-context, read-only (`isolation: "shared"`) PR reviews to **Claude Fable 5.2 (`effort: "medium"`)** reading `.github/REVIEW.md` from `master`.
- File new issues strictly via `bash .github/scripts/new-issue.sh` with `--type`, `--area`, `--milestone` or `--backlog`, and `--body` / `--body-file` containing `## Problem` (or `## Scope`) and `## Acceptance Criteria` (or `## Reproduction`).
- Workers in parallel waves own 1–3 disjoint issues in their own worktree, avoid chatting mid-task, send one concise completion or blocked report with PR links and verification evidence, and leave their worktree clean for retirement.
