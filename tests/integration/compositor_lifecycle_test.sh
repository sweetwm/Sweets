#!/usr/bin/env sh
set -eu

if [ "$#" -ne 6 ]; then
	printf 'usage: %s SERVER SWEETCTL XDG_CLIENT LOCK_CLIENT CONFIG ANIMATIONS\n' \
		"$0" >&2
	exit 2
fi

server=$1
sweetctl=$2
xdg_client=$3
lock_client=$4
config_source=$5
animations=$6
case $animations in
true | false) ;;
*)
	printf 'animations must be true or false\n' >&2
	exit 2
	;;
esac

test_root=$(mktemp -d "${TMPDIR:-/tmp}/sweets-lifecycle-test.XXXXXX")
runtime_dir=$test_root/runtime
config_dir=$test_root/config/sweets
state_dir=$test_root/state
server_log=$test_root/server.log
process_log=$test_root/server-process.log
valgrind_log=$test_root/valgrind.log
client_one_log=$test_root/client-one.log
client_two_log=$test_root/client-two.log
lock_one_log=$test_root/lock-one.log
lock_two_log=$test_root/lock-two.log
server_pid=
client_one_pid=
client_two_pid=
lock_pid=

dump_logs() {
	for file in "$server_log" "$process_log" "$valgrind_log" \
		"$client_one_log" "$client_two_log" "$lock_one_log" \
		"$lock_two_log"; do
		if [ -s "$file" ]; then
			printf '%s:\n' "$file" >&2
			sed -n '1,260p' "$file" >&2
		fi
	done
}

stop_pid() {
	target=$1
	if [ -n "$target" ] && kill -0 "$target" 2>/dev/null; then
		kill -KILL "$target" 2>/dev/null || true
		wait "$target" 2>/dev/null || true
	fi
}

cleanup() {
	status=$?
	trap - EXIT INT TERM
	stop_pid "$lock_pid"
	stop_pid "$client_one_pid"
	stop_pid "$client_two_pid"
	stop_pid "$server_pid"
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
printf '\nsweets.animations({ enabled = %s })\n' "$animations" \
	>>"$config_dir/sweets.lua"

if [ "${SWEETS_TEST_VALGRIND:-0}" = 1 ]; then
	HOME=$test_root \
	XDG_RUNTIME_DIR=$runtime_dir \
	XDG_CONFIG_HOME=$test_root/config \
	XDG_STATE_HOME=$state_dir \
	WLR_BACKENDS=headless \
	WLR_HEADLESS_OUTPUTS=1 \
	WLR_RENDERER=pixman \
	valgrind \
		--leak-check=full \
		--show-leak-kinds=definite,possible \
		--track-origins=yes \
		--error-exitcode=125 \
		--log-file="$valgrind_log" \
		"$server" "$server_log" >"$process_log" 2>&1 &
else
	HOME=$test_root \
	XDG_RUNTIME_DIR=$runtime_dir \
	XDG_CONFIG_HOME=$test_root/config \
	XDG_STATE_HOME=$state_dir \
	WLR_BACKENDS=headless \
	WLR_HEADLESS_OUTPUTS=1 \
	WLR_RENDERER=pixman \
		"$server" "$server_log" >"$process_log" 2>&1 &
fi
server_pid=$!

attempt_limit=500
if [ "${SWEETS_TEST_VALGRIND:-0}" = 1 ]; then
	attempt_limit=6000
fi

socket=
ready=false
attempt=0
while [ "$attempt" -lt "$attempt_limit" ]; do
	if ! kill -0 "$server_pid" 2>/dev/null; then
		wait "$server_pid" || true
		server_pid=
		printf 'integration server exited before becoming ready\n' >&2
		exit 1
	fi
	socket=$(find "$runtime_dir" -maxdepth 1 -name 'sweets-*.sock' \
		-print -quit)
	if [ -n "$socket" ] && grep -q 'new output HEADLESS-1' "$server_log" &&
		grep -q 'ready on WAYLAND_DISPLAY=' "$server_log"; then
		ready=true
		break
	fi
	attempt=$((attempt + 1))
	sleep 0.02
done
if [ "$ready" != true ]; then
	printf 'timed out waiting for integration server\n' >&2
	exit 1
fi
display=${socket##*/}
display=${display#sweets-}
display=${display%.sock}

ctl() {
	SWEETS_SOCKET=$socket XDG_RUNTIME_DIR=$runtime_dir "$sweetctl" "$@"
}

wait_for_file() {
	pattern=$1
	file=$2
	label=$3
	attempt=0
	while [ "$attempt" -lt "$attempt_limit" ]; do
		if grep -q "$pattern" "$file" 2>/dev/null; then
			return 0
		fi
		attempt=$((attempt + 1))
		sleep 0.02
	done
	printf 'timed out waiting for %s\n' "$label" >&2
	return 1
}

wait_for_view_count() {
	expected=$1
	attempt=0
	while [ "$attempt" -lt "$attempt_limit" ]; do
		views=$(ctl views)
		count=$(printf '%s\n' "$views" | grep -c '^view ' || true)
		if [ "$count" -eq "$expected" ]; then
			return 0
		fi
		attempt=$((attempt + 1))
		sleep 0.02
	done
	printf 'timed out waiting for %s mapped views\n' "$expected" >&2
	return 1
}

wait_for_output_count() {
	expected=$1
	attempt=0
	while [ "$attempt" -lt "$attempt_limit" ]; do
		outputs=$(ctl outputs)
		count=$(printf '%s\n' "$outputs" | grep -c '^output ' || true)
		if [ "$count" -eq "$expected" ]; then
			return 0
		fi
		attempt=$((attempt + 1))
		sleep 0.02
	done
	printf 'timed out waiting for %s outputs\n' "$expected" >&2
	return 1
}

wait_for_focused_view() {
	attempt=0
	while [ "$attempt" -lt "$attempt_limit" ]; do
		focused=$(ctl views | grep ' focused ' || true)
		if [ "$(printf '%s\n' "$focused" | grep -c '^view ' || true)" \
			-eq 1 ]; then
			printf '%s\n' "$focused"
			return 0
		fi
		attempt=$((attempt + 1))
		sleep 0.02
	done
	printf 'timed out waiting for focused view\n' >&2
	return 1
}

XDG_RUNTIME_DIR=$runtime_dir WAYLAND_DISPLAY=$display \
	"$xdg_client" sweets-lifecycle-one "Lifecycle One" \
	>"$client_one_log" 2>&1 &
client_one_pid=$!
XDG_RUNTIME_DIR=$runtime_dir WAYLAND_DISPLAY=$display \
	"$xdg_client" sweets-lifecycle-two "Lifecycle Two" \
	>"$client_two_log" 2>&1 &
client_two_pid=$!
wait_for_view_count 2
ctl workspaces | grep -q 'windows=2 layout=tile.* active$'

focused_before=$(wait_for_focused_view)
ctl focus prev >/dev/null
focused_after=$(wait_for_focused_view)
if [ "$focused_before" = "$focused_after" ]; then
	printf 'focus cycle did not change the focused view\n' >&2
	exit 1
fi

ctl action layout monocle >/dev/null
ctl workspaces | grep -q 'windows=2 layout=monocle.* active$'
ctl action layout tile >/dev/null
ctl workspace 2 >/dev/null
ctl workspaces | grep -q 'workspace HEADLESS-1 2 windows=0 .* active$'
ctl workspace 1 >/dev/null
ctl reload | grep -q '^config reloaded$'

XDG_RUNTIME_DIR=$runtime_dir WAYLAND_DISPLAY=$display \
	"$lock_client" >"$lock_one_log" 2>&1 &
lock_pid=$!
wait_for_file '^locked$' "$lock_one_log" 'first session lock'
if ctl views | grep -q ' focused '; then
	printf 'normal view retained focus while session was locked\n' >&2
	exit 1
fi
kill -KILL "$lock_pid"
wait "$lock_pid" 2>/dev/null || true
lock_pid=
wait_for_file 'session lock client disappeared' "$server_log" \
	'abandoned lock state'

kill -USR1 "$server_pid"
wait_for_output_count 2
ctl outputs | grep -q '^output HEADLESS-2 '

XDG_RUNTIME_DIR=$runtime_dir WAYLAND_DISPLAY=$display \
	"$lock_client" >"$lock_two_log" 2>&1 &
lock_pid=$!
wait_for_file '^locked$' "$lock_two_log" 'replacement session lock'
kill -USR2 "$server_pid"
wait_for_output_count 1
if ! kill -0 "$lock_pid" 2>/dev/null; then
	printf 'lock client exited during output removal\n' >&2
	exit 1
fi
kill -USR1 "$lock_pid"
wait_for_file '^unlocked$' "$lock_two_log" 'session unlock'
if ! wait "$lock_pid"; then
	lock_pid=
	printf 'replacement lock client failed\n' >&2
	exit 1
fi
lock_pid=
wait_for_focused_view >/dev/null

kill -TERM "$client_one_pid"
if ! wait "$client_one_pid"; then
	client_one_pid=
	printf 'first XDG client failed during disconnect\n' >&2
	exit 1
fi
client_one_pid=
wait_for_view_count 1
ctl close >/dev/null
if ! wait "$client_two_pid"; then
	client_two_pid=
	printf 'second XDG client failed during close\n' >&2
	exit 1
fi
client_two_pid=
wait_for_view_count 0

ctl quit | grep -q '^OK$'
if ! wait "$server_pid"; then
	server_pid=
	printf 'integration server failed during shutdown\n' >&2
	exit 1
fi
server_pid=

grep -q 'new output HEADLESS-2' "$server_log"
grep -q 'integration hotplug removing HEADLESS-2' "$server_log"
grep -q 'Sweets integration server exited' "$server_log"
