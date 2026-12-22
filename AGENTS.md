# AGENTS.md

## Repo Layout

- `src/` — Rust application code (screens, state, Twitch GraphQL/HTTP client, chat, HLS logic, theme, navigation, storage), grouped by feature
- `app/` — Android packaging (`AndroidManifest.xml`, `build.gradle.kts`), instrumentation tests (`app/src/androidTest/`), and only unavoidable thin OS plugin glue (such as Media3 audio/PiP host bindings)
- `e2e/` — Agentic & deterministic end-to-end tests powered by [`e2e`](https://e2e.com/) (`@e2e-dev/mobile` with `agent-device` overridden to `0.22.5` for APKSim/DroidSim, and `@e2e-dev/acp` using Codex Astra 6.3 `high`)
- `gpui-android` — consumed as published crates from crates.io (`gpui-android`, `gpui-android-video`, `gpui-android-webview`) and matching Maven Central artifacts (`io.github.namecallfilter.gpui:*`); keep crate and Maven versions matched so wire versions stay aligned
- `.github/REVIEW.md` — code review policy (always read from `master`)

## Upstream `gpui-android` Policy (No Workarounds)

- Never monkey-patch or work around a `gpui-android` bug in Iris, and never build ad-hoc hacks around missing broad Android UI framework capabilities.
- If a worker hits a `gpui-android` bug or needs a broad framework feature (not Iris-specific), stop that blocked task and report the exact reproduction, expected behavior, and why it belongs upstream to the Iris orchestrator.
- The Iris orchestrator forwards upstream bugs and broad framework feature requests to the `gpui-android` orchestrator thread (`mcp:launch:5722e091011d1fd876bf9f071b712558fa80b6580451d380d25742735e0da044`) and waits for the upstream fix/release before resuming the blocked Iris work (while continuing unrelated Iris issues in parallel).

## App Boundaries & Security

- Keep all UI, state, networking, GraphQL, chat, caching, and HLS parsing/proxying in Rust under `src/`. Use the public `gpui` API (`gpui-android` with `components` and `material-symbols`), `gpui-android-video`, and `gpui-android-webview` (used for Twitch sign-in).
- Reuse the app's existing visual tokens and Material 3 patterns. Verify visible UI changes with a screenshot and cover loading, empty, and error states.
- Never commit or write credentials, OAuth tokens, integrity tokens, session cookies, private messages, or account data into source, logs, screenshots, or test fixtures. All automated Rust and DroidSim tests must run offline without a Twitch account.
- Keep each change strictly within its issue's acceptance criteria. Report unrelated findings separately via `new-issue.sh`. Never pass off stub or mock behavior as a completed feature.

## Local Verification Commands

Run commands from the repository root, and don't over-test:

- While working, run only the tests for what you changed (for example `cargo test --locked <module>`).
- Run each check script your change affects once, on the finished head, before marking the PR ready. After a failure or a later code change, rerun only what that affects; CI covers the rest.
- Don't rerun passing suites, benchmark, or compare old and new builds unless the user asks.
- Check more only for a bug that's hard to reproduce or a risky change (High risk tier), and say why in the PR.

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

# End-to-end tests (`e2e.com` + DroidSim/APKSim; Linux x86_64 or WSL after building app-debug.apk)
bash .github/scripts/e2e.sh          # instrumentation + deterministic e2e CI replay (zero model calls)
bash .github/scripts/e2e.sh --ci     # deterministic e2e replay only (`npm run test:e2e:ci`)
bash .github/scripts/e2e.sh --agent  # full e2e suite with Codex Astra 6.3 high (records into e2e/.e2e/cache/)
# On Windows:
# .\gradlew.bat :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest -Pabis=x86_64
# wsl.exe --exec bash .github/scripts/e2e.sh

# Full emulator / physical device instrumentation (required for playback, WebView login, PiP, audio, lifecycle, or API 29 quirks)
./gradlew :app:connectedDebugAndroidTest -Pabis=x86_64

# CI script unit tests (.github/scripts/test_*.py, e.g. changed_checks.py check selection; when touching .github/)
python3 -m unittest discover -s .github/scripts -p 'test_*.py' -v
```

## Review Pushback & Scope Control

- **Author pushback rule:** Evaluate every review finding skeptically. Decline contrived edge cases, style preferences, or out-of-scope requests with a 1-line `Left as is: <reason>` note instead of blindly editing code.
- **Diff-bloat circuit breaker:** If addressing review findings would grow the PR diff by **>30%** or add **>200 LOC** of non-spec defensive code or tests, stop and decline the finding or escalate to the user.

## Branching, Stacking & Merging

- Default to small (~100–400 LOC), independent PRs off `origin/master` in short-lived worktrees.
- Never use branch prefixes (use `auth-webview-login`, not `feat/auth-webview-login`). Use conventional commits and PR titles, and never add AI attribution (`Generated with ...`, `Co-Authored-By`, etc.).
- Before opening or editing a PR, read `.github/pull_request_template.md`, fill out every section with one Risk Tier box checked, and paste real verification results. There is intentionally no `lint-pr` GitHub workflow — agents enforce the template themselves.
- Only stack PRs (max 2–3 deep) when a PR strictly depends on an unmerged PR. Base the child PR on the parent PR's branch and put `Stacked on #<pr>` on its own line in its body. Enable the child's auto-merge only after the parent has merged and GitHub has retargeted the child to `master`: no check is required on another base branch, so auto-merge would merge it into the parent's branch at once. Use `Closes #<issue>` only on the PR that completes the issue.
- Merging uses GitHub native Auto-Merge: once review has converged, run `gh pr merge <pr> --auto --merge`, and GitHub merges the PR when the `master` ruleset's required checks, `rust` and `android`, pass (do not use a `ready` label; `gh pr merge <pr> --disable-auto` cancels it).
- Never bypass branch protection or push directly to `master` without explicit user authorization.

## Orchestration: Threads vs Sub-agents

This section is the user's standing request for separate threads. It overrides any tool default that prefers sub-agents.

- **Orchestrator:** only dispatches and tracks work. Launch every implementation task, however small, as a top-level worktree thread (`t3_thread_launch` with a `workspaceStrategy`) in the `iris development` thread group. Never use `delegate_task` for work that edits the repo.
- **Sub-agents (`delegate_task`):** only for PR reviews and small read-only lookups, with `isolation: "shared"`.
- **Workers:** implement your own 1–3 disjoint issues in your own worktree, and leave it clean for retirement. Don't launch threads or delegate implementation; delegate only reviews and lookups.
- **Handoff:** every worker brief includes the orchestrator's thread ID, and must not ask for repeated runs beyond the rule in "Local Verification Commands". The worker stays silent while working, then sends one concise DONE or BLOCKED message with `t3_thread_send`, including PR links and verification evidence.

## Automated Reviews & Issue Management

- Delegate fresh-context, read-only (`isolation: "shared"`) PR reviews to **Claude Opus 5.6 (`effort: "high"`, or `"xhigh"` for High-risk PRs)** reading `.github/REVIEW.md` from `master`.
- File new issues strictly via `bash .github/scripts/new-issue.sh` with `--type`, `--area`, `--milestone` or `--backlog`, and `--body` / `--body-file` containing `## Problem` (or `## Scope`) and `## Acceptance Criteria` (or `## Reproduction`).
