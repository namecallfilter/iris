#!/usr/bin/env bash
set -euo pipefail

./gradlew :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest -Pabis=x86_64
