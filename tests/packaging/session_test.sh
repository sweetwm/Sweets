#!/usr/bin/env sh
set -eu

if [ "$#" -ne 1 ]; then
	printf 'usage: %s <sweets-session>\n' "$0" >&2
	exit 2
fi

launcher_dir=$(CDPATH='' cd -- "$(dirname -- "$1")" && pwd)
launcher=$launcher_dir/$(basename -- "$1")
base=$(mktemp -d /tmp/sweets-session-test-XXXXXX)
runtime=$base/runtime

cleanup() {
	chmod -R u+rwx "$base" 2>/dev/null || :
	rm -rf "$base"
}
trap cleanup EXIT INT TERM

mkdir -m 0700 "$runtime"

run_launcher() {
	HOME=$base \
	XDG_RUNTIME_DIR=$runtime \
	SWEETS_BINARY=/bin/true \
	SWEETS_SESSION_LOG=$base/session.log \
		"$launcher" >/dev/null 2>&1
}

run_launcher

chmod 0750 "$runtime"
if run_launcher; then
	printf 'launcher accepted a group-accessible runtime directory\n' >&2
	exit 1
fi
chmod 0700 "$runtime"

chmod 0500 "$runtime"
if run_launcher; then
	printf 'launcher accepted a non-writable runtime directory\n' >&2
	exit 1
fi
chmod 0700 "$runtime"

mv "$runtime" "$base/runtime-real"
ln -s runtime-real "$runtime"
if run_launcher; then
	printf 'launcher accepted a runtime-directory symlink\n' >&2
	exit 1
fi
rm "$runtime"
mv "$base/runtime-real" "$runtime"

if (
	cd "$base"
	HOME=$base \
	XDG_RUNTIME_DIR=runtime \
	SWEETS_BINARY=/bin/true \
	SWEETS_SESSION_LOG=$base/session.log \
		"$launcher" >/dev/null 2>&1
); then
	printf 'launcher accepted a relative runtime-directory path\n' >&2
	exit 1
fi
