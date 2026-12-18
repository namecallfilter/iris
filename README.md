# Iris

A Twitch client for Android written in Rust with [gpui-android](https://github.com/namecallfilter/gpui-android).

## Prerequisites

- Stable Rust (`rustup target add aarch64-linux-android x86_64-linux-android`) + nightly `rustfmt` (`rustup toolchain install nightly --profile minimal --component rustfmt`)
- [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk) (`cargo install cargo-ndk --locked --version 4.1.2`)
- JDK 17 or newer
- Android SDK with API 37 and NDK version from [gradle.properties](gradle.properties) (`ANDROID_HOME` set)

## Build & Install

```sh
./gradlew :app:installDebug -Pabis=x86_64
```

Use `-Pabis=arm64-v8a` for a physical ARM64 phone or omit `-Pabis` to build both ABIs. On Windows PowerShell, use `.\gradlew.bat`.

## Verification

```sh
bash .github/scripts/rust-checks.sh
bash .github/scripts/android-checks.sh
bash .github/scripts/e2e.sh
```

`e2e.sh` sets up the pinned Android CLI (`ANDROID_CLI_APKSIM=1`), syncs `e2e/node_modules`, and runs both Android instrumentation tests and the [`e2e`](https://e2e.com/) suite (`e2e/`, using `@e2e-dev/mobile` with `agent-device@0.22.5` on APKSim/DroidSim and `@e2e-dev/acp` with Codex Astra 6.3 `high`).

- **CI / deterministic replay (zero model calls):** `bash .github/scripts/e2e.sh --ci`
- **Local agentic E2E (Codex subscription):** `bash .github/scripts/e2e.sh --agent`
- **Windows:** build APKs with `.\gradlew.bat :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest -Pabis=x86_64` and run APKSim + `e2e` in WSL, or run instrumentation on a connected emulator/device with `.\gradlew.bat :app:connectedDebugAndroidTest -Pabis=x86_64`.

See [AGENTS.md](AGENTS.md) for architecture boundaries, PR conventions, and the merge queue workflow.
