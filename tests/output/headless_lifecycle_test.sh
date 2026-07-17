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
env_log=$test_root/environment.log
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
printf '\n%s\n%s\n%s\n' \
	'sweets.env("SWEETS_TEST_ENV_VALUE", "startup")' \
	'sweets.env("SWEETS_TEST_ENV_REMOVED", "startup")' \
	'sweets.monitor("HEADLESS-1", { adaptive_sync = true })' \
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

wait_for_log_count() {
	pattern=$1
	minimum=$2
	attempt=0
	while [ "$attempt" -lt 300 ]; do
		count=$(grep -c "$pattern" "$log_file" || true)
		if [ "$count" -ge "$minimum" ]; then
			return 0
		fi
		attempt=$((attempt + 1))
		sleep 0.02
	done
	printf 'timed out waiting for log pattern: %s\n' "$pattern" >&2
	return 1
}

capture_environment() {
	rm -f -- "$env_log"
	ctl action spawn "env > '$env_log'" >/dev/null
	attempt=0
	while [ "$attempt" -lt 300 ]; do
		if [ -s "$env_log" ]; then
			return 0
		fi
		attempt=$((attempt + 1))
		sleep 0.02
	done
	printf 'timed out waiting for spawned environment capture\n' >&2
	return 1
}

# An unchanged unsupported startup fallback must not poison a watched save
reloads=$(grep -c 'config reloaded' "$log_file" || true)
candidate=$config_dir/sweets.lua.next
cp "$config_dir/sweets.lua" "$candidate"
printf '\n-- unchanged monitor reload regression\n' >>"$candidate"
mv "$candidate" "$config_dir/sweets.lua"
wait_for_log_count 'config reloaded' $((reloads + 1))
ctl config-error | grep -q '^error false$'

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

# A later output rejection must roll back staged environment changes
failures=$(grep -c 'config output apply failed' "$log_file" || true)
sed -e 's/SWEETS_TEST_ENV_VALUE", "startup/SWEETS_TEST_ENV_VALUE", "candidate/' \
	-e '/SWEETS_TEST_ENV_REMOVED/d' "$config_dir/sweets.lua" >"$candidate"
mv "$candidate" "$config_dir/sweets.lua"
wait_for_log_count 'config output apply failed' $((failures + 1))
capture_environment
grep -q '^SWEETS_TEST_ENV_VALUE=startup$' "$env_log"
grep -q '^SWEETS_TEST_ENV_REMOVED=startup$' "$env_log"

# Once the full reload succeeds, changed values commit and removed keys unset
reloads=$(grep -c 'config reloaded' "$log_file" || true)
sed 's/HEADLESS-1", { adaptive_sync = true/HEADLESS-1", { adaptive_sync = false/' \
	"$config_dir/sweets.lua" >"$candidate"
mv "$candidate" "$config_dir/sweets.lua"
wait_for_log_count 'config reloaded' $((reloads + 1))
capture_environment
grep -q '^SWEETS_TEST_ENV_VALUE=candidate$' "$env_log"
if grep -q '^SWEETS_TEST_ENV_REMOVED=' "$env_log"; then
	printf 'removed config environment key remained exported\n' >&2
	exit 1
fi

kill -TERM "$pid"
if ! wait "$pid"; then
	pid=
	printf 'sweets failed during output teardown\n' >&2
	exit 1
fi
pid=

grep -q 'Sweets exited' "$log_file"
