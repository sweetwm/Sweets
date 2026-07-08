#include "session/session.h"

#include <stdbool.h>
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

#define SWEETS_SESSION_SLICE "sweets-session.slice"

bool sweets_session_managed(void) {
	const char *flag = getenv("SWEETS_SESSION");
	return flag != NULL && flag[0] == '1' && flag[1] == '\0';
}

// Slice-based autostart tracking needs the systemd user manager. SWEETS_SESSION
// only means "launched by sweets-session", so probe for a systemd-booted system
// (same check as sd_booted) and fall back to plain spawning elsewhere (Artix,
// runit/OpenRC/dinit, FreeBSD, ...)
static bool session_slice_available(void) {
	return sweets_session_managed() &&
	       access("/run/systemd/system/", F_OK) == 0;
}

void sweets_session_spawn_autostart(const char *cmd) {
	if (cmd == NULL) {
		return;
	}
	if (!session_slice_available()) {
		sweets_spawn_detached(cmd);
		return;
	}
	const char *slice_arg = "--slice=" SWEETS_SESSION_SLICE;
	const char *argv[] = {"systemd-run", "--user", "--scope", "--quiet",
		"--collect", slice_arg, "--property=TimeoutStopSec=5s",
		"/bin/sh", "-c", cmd, NULL};
	sweets_spawn_detached_argv(argv);
}

void sweets_session_reset_autostart(void) {
	if (!session_slice_available()) {
		return;
	}
	sweets_spawn_sync("systemctl --user stop " SWEETS_SESSION_SLICE
			  " 2>/dev/null; :");
}

void sweets_session_start(struct sweets_compositor *compositor) {
	if (!sweets_session_managed()) {
		return;
	}

	sweets_spawn_detached(
		"command -v dbus-update-activation-environment >/dev/null "
		"2>&1 && "
		"dbus-update-activation-environment "
		"--systemd " SWEETS_SESSION_ENV_VARS
		"; command -v systemctl >/dev/null 2>&1 && "
		"systemctl --user start --no-block sweets-session.target "
		"&& systemctl --user try-restart "
		"--no-block " SWEETS_SESSION_PORTAL_UNITS);
	wlr_log(WLR_INFO,
		"session integration: synced activation env, started "
		"sweets-session.target, refreshed portals "
		"(WAYLAND_DISPLAY=%s)",
		compositor->socket);
}

void sweets_session_stop(struct sweets_compositor *compositor) {
	(void)compositor;
	if (!sweets_session_managed()) {
		return;
	}
	// Stop the autostart slice too so daemonizing exec_once children die
	// with the session instead of leaking into the next login
	sweets_spawn_detached(
		"command -v systemctl >/dev/null 2>&1 && "
		"systemctl --user stop --no-block " SWEETS_SESSION_SLICE
		" sweets-session.target");
}
