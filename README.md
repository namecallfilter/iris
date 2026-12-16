# Iris

A Twitch client for Android written in Rust with [gpui-native](https://github.com/namecallfilter/gpui-native).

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

On Windows, build both APKs with `.\gradlew.bat :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest -Pabis=x86_64` and run DroidSim via `wsl.exe --exec bash .github/scripts/e2e.sh`, or run instrumentation directly on an emulator/device with `.\gradlew.bat :app:connectedDebugAndroidTest -Pabis=x86_64`.

See [AGENTS.md](AGENTS.md) for architecture boundaries, PR conventions, and the merge queue workflow.
