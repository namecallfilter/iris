#!/usr/bin/env bash
set -euo pipefail

# Run Iris instrumentation tests and e2e.com tests on DroidSim / APKSim.
# Usage:
#   bash .github/scripts/e2e.sh          # instrumentation + e2e deterministic CI replay
#   bash .github/scripts/e2e.sh --ci     # e2e deterministic CI replay only (zero model calls)
#   bash .github/scripts/e2e.sh --agent  # full e2e suite including Codex Astra 6.3 high agent tests
mode="${1:-all}"
case "$mode" in
	all|--ci|--agent) ;;
	*) echo "Usage: bash .github/scripts/e2e.sh [all|--ci|--agent]" >&2; exit 2 ;;
esac

version=1.1.17205650
sha256=9f1f16d70fb7b760920750161a51d2b91f82af6493b04b8c06c6cad938d7bd3d
cli_dir="${XDG_CACHE_HOME:-$HOME/.cache}/iris-tools/$version"
cli="$cli_dir/android"

if [[ ! -x "$cli" ]]; then
	mkdir -p "$cli_dir"
	curl -fsSL "https://dl.google.com/android/cli/$version/linux_x86_64/android" -o "$cli.$$"
	echo "$sha256  $cli.$$" | sha256sum -c -
	chmod +x "$cli.$$"
	mv "$cli.$$" "$cli"
fi

export PATH="$cli_dir:$PATH"
export ANDROID_CLI_APKSIM=1
export E2E_TELEMETRY_DISABLED=1

if [[ "$mode" == "all" ]]; then
	# 1. Android instrumentation tests on APKSim
	sim=("$cli" --no-metrics apksim --)
	instance="iris-$$-$RANDOM"
	cleanup() {
		"${sim[@]}" reset "$instance" >/dev/null 2>&1 || true
	}
	trap cleanup EXIT

	apk=app/build/outputs/apk
	metadata="$apk/androidTest/debug/output-metadata.json"
	test_package=$(python3 -c 'import json, sys; print(json.load(sys.stdin)["applicationId"])' < "$metadata")

	"${sim[@]}" install --instance "$instance" "$apk/debug/app-debug.apk"
	"${sim[@]}" install --instance "$instance" "$apk/androidTest/debug/app-debug-androidTest.apk"
	output=$("${sim[@]}" am --instance "$instance" instrument -w -r --timeout 120 -e notAnnotation io.github.namecallfilter.iris.EmulatorOnly "$test_package/io.github.namecallfilter.iris.IrisTestRunner")
	printf '%s\n' "$output"

	python3 - "$output" <<'PY'
import sys

output = sys.argv[1]
STARTED, PASSED = 1, 0
ENDINGS = {-1: "failed", -2: "failed", -3: "ignored", -4: "skipped by assumption"}

status = {}
key = ""
expected = ended = passed = 0
running = run_ended = None
problems = []

for line in output.splitlines():
    kind, _, value = line.partition(": ")
    if kind == "INSTRUMENTATION_STATUS":
        key, _, status[key] = value.partition("=")
    elif kind == "INSTRUMENTATION_STATUS_CODE":
        code = int(value)
        test = f"{status.get('class')}#{status.get('test')}"
        expected = int(status.get("numtests", expected or 0))
        running = test if code == STARTED else None
        if code == PASSED:
            passed += 1
        elif code != STARTED:
            ending = ENDINGS.get(code, f"ended with {code}")
            stack = status.get("stack", "").rstrip()
            problems.append(f"{test} {ending}" + (f"\n{stack}" if stack else ""))
        if code != STARTED:
            ended += 1
        status, key = {}, ""
    elif kind == "INSTRUMENTATION_CODE":
        run_ended = int(value)
    elif line.startswith("INSTRUMENTATION_"):
        key = ""
        if kind != "INSTRUMENTATION_RESULT":
            problems.append(line)
    elif key:
        status[key] += f"\n{line}"

if running:
    problems.append(f"{running} did not end")
if ended != expected:
    problems.append(f"{ended} of {expected} tests ran")
if not ended:
    problems.append("no tests ran")
if run_ended != -1:
    problems.append(f"instrumentation ended with code {run_ended}")

if problems:
    for p in problems:
        print(f"FAIL: {p}", file=sys.stderr)
    sys.exit(1)

print(f"OK ({passed} tests)")
PY
fi

# 2. e2e.com suite on APKSim
if [[ -d e2e ]]; then
	(
		cd e2e
		lock_sha=$(sha256sum package-lock.json | awk '{print $1}')
		stamp="node_modules/.iris-lock.sha256"
		if [[ ! -d node_modules || ! -f "$stamp" || "$(cat "$stamp")" != "$lock_sha" ]]; then
			npm ci
			printf '%s\n' "$lock_sha" > "$stamp"
		fi
		npm run typecheck
		if [[ "$mode" == "--agent" ]]; then
			npm run test:e2e
		else
			npm run test:e2e:ci
		fi
	)
fi
