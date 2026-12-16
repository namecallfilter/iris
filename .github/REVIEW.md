# Reviewing Iris

Always read this policy from `master`. A PR modifying this file is reviewed under the existing `master` version.

Return `LGTM` with no comments when there are no actionable defects.

## Signal Bar

Report a defect only when the diff introduces it and a user, tester, or maintainer can realistically hit it:
- State the concrete trigger, observable failure, and exact `file:line`.
- Group repeated instances of the same root cause into one finding.
- Skip style nits, formatting (handled by `rustfmt`/Clippy), hypothetical inputs, unrelated cleanup, and speculative abstractions.

## High-Priority Bug Classes

- **Security & privacy leaks:** OAuth tokens, integrity tokens, session cookies, private messages, or user account data written to logs, crash output, unencrypted storage, screenshots, or test fixtures.
- **Lifecycle & cancellation leaks:** Sign-out, account switch, channel switch, or Activity recreation leaving stale GraphQL requests, chat WebSocket/IRC connections, timers, or background audio/video playback active.
- **Chat & API correctness:** Duplicate chat messages after reconnect, dropped or looping pagination cursors, broken GraphQL nullability/error handling, or unbounded caches, emote maps, and chat buffers.
- **UI thread & platform invariants:** Blocking the Rust app thread or Android main thread, broken predictive back/navigation state, broken TalkBack/accessibility semantics, or API 29 incompatibilities.
- **CI & merge-queue safety:** Workflows running untrusted PR code with write permissions, bypassing required checks, or merging a revision different from the one tested.

## Risk Tiers & Convergence

- **Low risk** (docs, test-only PRs, routine styling/copy tweaks): **0 or 1** quick review pass. CI and local checks are the gate.
- **Medium risk** (ordinary screens, navigation, GraphQL queries, non-lifecycle UI and chat features): **1 thorough pass**.
- **High risk** (auth/tokens/WebView cookies, Media3 playback/HLS/audio/PiP, concurrency/reconnects, Android lifecycle, CI/merge-queue/releases): **1 thorough pass** verifying the affected failure modes with evidence.

Round 2+ must be **diff-only** against round 1 findings — do not re-review unchanged code for new nits. Hard cap: **2 rounds** (3 max for High risk). If unresolved after the cap, stop and escalate to a human with the concrete decision needed.

## Automated Reviewer Model Preference

- Prefer a low-noise primary reviewer (`Claude Fable 5.2`, `effort: "medium"`) running in a fresh, read-only context (`isolation: "shared"`).
