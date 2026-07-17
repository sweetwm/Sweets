#!/usr/bin/env sh
set -eu

if [ "$#" -ne 3 ]; then
	printf 'usage: %s SWEETS SWEETCTL CONFIG\n' "$0" >&2
	exit 2
fi

sweets=$1
sweetctl=$2
config_source=$3
test_root=$(mktemp -d "${TMPDIR:-/tmp}/sweets-output-test.XXXXXX")
runtime_dir=$test_root/runtime
config_dir=$test_root/config/sweets
state_dir=$test_root/state
log_file=$test_root/sweets.log
process_log=$test_root/process.log
valgrind_log=$test_root/valgrind.log
pid=

dump_logs() {
	for file in "$log_file" "$process_log" "$valgrind_log"; do
		if [ -s "$file" ]; then
			printf '%s:\n' "$file" >&2
			sed -n '1,240p' "$file" >&2
		fi
	done
}

cleanup() {
	status=$?
	trap - EXIT INT TERM
	if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
		kill -TERM "$pid" 2>/dev/null || true
		wait "$pid" 2>/dev/null || true
	fi
	if [ "$status" -ne 0 ]; then
		dump_logs
	fi
	rm -rf -- "$test_root"
	exit "$status"
}
trap cleanup EXIT INT TERM

mkdir -m 0700 "$runtime_dir"
mkdir -p "$config_dir" "$state_dir"
cp "$config_source" "$config_dir/sweets.lua"
printf '\nsweets.monitor("HEADLESS-1", { adaptive_sync = true })\n' \
	>>"$config_dir/sweets.lua"

if [ "${SWEETS_TEST_VALGRIND:-0}" = 1 ]; then
	HOME=$test_root \
	XDG_RUNTIME_DIR=$runtime_dir \
	XDG_CONFIG_HOME=$test_root/config \
	XDG_STATE_HOME=$state_dir \
	WLR_BACKENDS=headless \
	WLR_HEADLESS_OUTPUTS=2 \
	WLR_RENDERER=pixman \
	valgrind \
		--leak-check=full \
		--show-leak-kinds=definite,possible \
		--track-origins=yes \
		--error-exitcode=125 \
		--log-file="$valgrind_log" \
		"$sweets" -l "$log_file" >"$process_log" 2>&1 &
else
	HOME=$test_root \
	XDG_RUNTIME_DIR=$runtime_dir \
	XDG_CONFIG_HOME=$test_root/config \
	XDG_STATE_HOME=$state_dir \
	WLR_BACKENDS=headless \
	WLR_HEADLESS_OUTPUTS=2 \
	WLR_RENDERER=pixman \
		"$sweets" -l "$log_file" >"$process_log" 2>&1 &
fi
pid=$!

ready=false
socket=
attempt=0
attempt_limit=300
if [ "${SWEETS_TEST_VALGRIND:-0}" = 1 ]; then
	attempt_limit=6000
fi
while [ "$attempt" -lt "$attempt_limit" ]; do
	if ! kill -0 "$pid" 2>/dev/null; then
		wait "$pid" || true
		pid=
		printf 'sweets exited before both outputs were published\n' >&2
		exit 1
	fi
	socket=$(find "$runtime_dir" -maxdepth 1 -name 'sweets-*.sock' \
		-print -quit)
	if [ -n "$socket" ] && [ -f "$log_file" ] &&
		[ "$(grep -c 'new output ' "$log_file" || true)" -ge 2 ] &&
		grep -q 'ready on WAYLAND_DISPLAY=' "$log_file"; then
		ready=true
		break
	fi
	attempt=$((attempt + 1))
	sleep 0.02
done

if [ "$ready" != true ]; then
	printf 'timed out waiting for both outputs\n' >&2
	exit 1
fi

if [ -z "$socket" ]; then
	printf 'output test IPC socket was not created\n' >&2
	exit 1
fi

ctl() {
	SWEETS_SOCKET=$socket XDG_RUNTIME_DIR=$runtime_dir "$sweetctl" "$@"
}

ctl output all power off >/dev/null
if response=$(ctl output all power on 2>&1); then
	printf 'output all unexpectedly accepted every output\n' >&2
	exit 1
fi
printf '%s\n' "$response" | grep -q '^ERR output all partially applied$'
printf '%s\n' "$response" | grep -q '^HEADLESS-1 ERR not applied$'
printf '%s\n' "$response" | grep -q '^HEADLESS-2 OK$'
ctl output HEADLESS-1 | grep -q '^enabled false$'
ctl output HEADLESS-2 | grep -q '^enabled true$'

# Clear the rejected startup request while disabled, then power back on
ctl output HEADLESS-1 adaptive_sync off >/dev/null
ctl output HEADLESS-1 power on >/dev/null

if response=$(ctl output HEADLESS-2 adaptive_sync on 2>&1); then
	printf 'unsupported adaptive sync was unexpectedly accepted\n' >&2
	exit 1
fi
printf '%s\n' "$response" | grep -q 'active config unchanged'
ctl output HEADLESS-2 scale 1.5 >/dev/null
ctl output HEADLESS-2 | grep -q '^scale 1.50$'

# Reload must reject the file request and preserve the runtime state above
if response=$(ctl reload 2>&1); then
	printf 'reload unexpectedly accepted unsupported output state\n' >&2
	exit 1
fi
printf '%s\n' "$response" | grep -q '^ERR config reload failed; kept current$'
ctl config-error | grep -q \
	'^message output configuration rejected; kept current config$'
ctl output HEADLESS-1 | grep -q '^enabled true$'
ctl output HEADLESS-2 | grep -q '^scale 1.50$'

kill -TERM "$pid"
if ! wait "$pid"; then
	pid=
	printf 'sweets failed during output teardown\n' >&2
	exit 1
fi
pid=

grep -q 'Sweets exited' "$log_file"
