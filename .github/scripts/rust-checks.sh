#!/usr/bin/env bash
set -euo pipefail

export CARGO_PROFILE_TEST_DEBUG=0

cargo +nightly fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --target aarch64-linux-android -- -D warnings -A clippy::missing_const_for_thread_local
cargo test --locked
