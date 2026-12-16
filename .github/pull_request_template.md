## Intent / Linked Issue

- Closes #<!-- issue number, or briefly state why this change exists -->
<!-- If stacked on another PR, add on its own line: Depends-On: #<pr-number> -->

## Risk Tier

- [ ] **Low** (docs, test-only, or routine styling/copy tweaks)
- [ ] **Medium** (ordinary screens, navigation, GraphQL queries, non-lifecycle UI/chat)
- [ ] **High** (auth/tokens/WebView, playback/HLS/audio/PiP, concurrency, lifecycle, CI/release)

## Verification & Evidence

- [ ] `bash .github/scripts/rust-checks.sh`
- [ ] `bash .github/scripts/android-checks.sh`
- [ ] `bash .github/scripts/e2e.sh` / emulator or device tests (paste command, result, and screenshots for UI changes)

## Left as is / Rejected alternatives

- <!-- 1-line notes for declined review nits or alternatives considered, or "None" -->

## How to revert

- Revert this merge commit (`git revert -m 1 <sha>`).<!-- Note any follow-up if storage/CI/ruleset changes are involved -->
