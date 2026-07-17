#!/usr/bin/env sh
set -eu

if [ "$#" -ne 1 ]; then
	printf 'usage: %s CRASH_HELPER\n' "$0" >&2
	exit 2
fi

helper=$1
test_root=$(mktemp -d "${TMPDIR:-/tmp}/sweets-crash-test.XXXXXX")
stderr_log=$test_root/stderr.log
crash_log=$test_root/crash.log
trap 'rm -rf -- "$test_root"' EXIT INT TERM

"$helper" inspect

ulimit -c 0
set +e
"$helper" crash "$crash_log" >/dev/null 2>"$stderr_log"
status=$?
set -e

if [ "$status" -ne 139 ]; then
	printf 'fatal handler returned status %s instead of SIGSEGV status 139\n' \
		"$status" >&2
	exit 1
fi

for log in "$stderr_log" "$crash_log"; do
	grep -q '^=== Sweets fatal signal ===$' "$log"
	grep -q '^signal: SIGSEGV (invalid memory access)$' "$log"
	grep -q 'unwinding is not signal-safe' "$log"
	grep -q 'Inspect the core dump with a debugger' "$log"
	if grep -q '^backtrace:' "$log"; then
		printf 'fatal handler attempted an in-process backtrace\n' >&2
		exit 1
	fi
done
