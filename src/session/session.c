#include "session/session.h"

#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "process/spawn.h"

#define SWEETS_SESSION_ENV_VARS                                                \
	"WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE"

#define SWEETS_SESSION_PORTAL_UNITS                                            \
	"xdg-desktop-portal.service xdg-desktop-portal-gtk.service "           \
	"xdg-desktop-portal-wlr.service"

#define SWEETS_SESSION_TARGET "sweets-session.target"

bool sweets_session_managed(void) {
	const char *flag = getenv("SWEETS_SESSION");
	return flag != NULL && flag[0] == '1' && flag[1] == '\0';
}

static bool session_is_real(struct sweets_compositor *compositor) {
	return sweets_session_managed() && compositor->session != NULL;
}

// fall back to plain spawning elsewhere (Artix runit/OpenRC/
// dinit, FreeBSD, ...)
static bool session_slice_available(struct sweets_compositor *compositor) {
	return session_is_real(compositor) &&
	       access("/run/systemd/system/", F_OK) == 0;
}

static void session_slice_name(
	struct sweets_compositor *compositor, char *buf, size_t len) {
	const char *display =
		compositor->socket ? compositor->socket : "unknown";
	char safe[64];
	size_t i = 0;
	for (; display[i] != '\0' && i < sizeof(safe) - 1; i++) {
		char c = display[i];
		bool ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
			  (c >= '0' && c <= '9');
		safe[i] = ok ? c : '_';
	}
	safe[i] = '\0';
	snprintf(buf, len, "sweets-session-%s.slice", safe);
}

void sweets_session_spawn_autostart(
	struct sweets_compositor *compositor, const char *cmd) {
	if (cmd == NULL) {
		return;
	}
	if (!session_slice_available(compositor)) {
		sweets_spawn_detached(cmd);
		return;
	}
	char slice[128];
	session_slice_name(compositor, slice, sizeof(slice));
	char slice_arg[160];
	snprintf(slice_arg, sizeof(slice_arg), "--slice=%s", slice);
	const char *argv[] = {"systemd-run", "--user", "--scope", "--quiet",
		"--collect", slice_arg, "--property=TimeoutStopSec=5s",
		"/bin/sh", "-c", cmd, NULL};
	sweets_spawn_detached_argv(argv);
}

void sweets_session_reset_autostart(struct sweets_compositor *compositor) {
	if (!session_slice_available(compositor)) {
		return;
	}
	char slice[128];
	session_slice_name(compositor, slice, sizeof(slice));
	char cmd[256];
	snprintf(cmd, sizeof(cmd),
		"systemctl --user stop %s 2>/dev/null; :", slice);
	sweets_spawn_sync(cmd);
}

void sweets_session_start(struct sweets_compositor *compositor) {
	if (!session_is_real(compositor)) {
		return;
	}

	sweets_spawn_detached(
		"command -v dbus-update-activation-environment >/dev/null "
		"2>&1 && "
		"dbus-update-activation-environment "
		"--systemd " SWEETS_SESSION_ENV_VARS
		"; command -v systemctl >/dev/null 2>&1 && "
		"systemctl --user start --no-block " SWEETS_SESSION_TARGET
		" && systemctl --user try-restart "
		"--no-block " SWEETS_SESSION_PORTAL_UNITS);
	wlr_log(WLR_INFO,
		"session integration: synced activation env, started "
		"sweets-session.target, refreshed portals "
		"(WAYLAND_DISPLAY=%s)",
		compositor->socket);
}

void sweets_session_stop(struct sweets_compositor *compositor) {
	if (!session_is_real(compositor)) {
		return;
	}
	char slice[128];
	session_slice_name(compositor, slice, sizeof(slice));
	char cmd[512];
	snprintf(cmd, sizeof(cmd),
		"command -v systemctl >/dev/null 2>&1 && "
		"systemctl --user stop --no-block %s " SWEETS_SESSION_TARGET,
		slice);
	sweets_spawn_detached(cmd);
}
