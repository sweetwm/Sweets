#include "session/session.h"

#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "process/spawn.h"
#include "session/capabilities.h"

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

static struct sweets_session_plan session_plan_for(
	struct sweets_compositor *compositor) {
	struct sweets_session_capabilities capabilities;
	sweets_session_capabilities_detect(&capabilities);
	return sweets_session_plan_build(
		session_is_real(compositor), &capabilities);
}

static bool session_slice_available(struct sweets_compositor *compositor) {
	return session_plan_for(compositor).use_scope;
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
		sweets_spawn_supervised(compositor->processes, cmd);
		return;
	}
	char slice[128];
	session_slice_name(compositor, slice, sizeof(slice));
	char slice_arg[160];
	snprintf(slice_arg, sizeof(slice_arg), "--slice=%s", slice);
	const char *argv[] = {"systemd-run", "--user", "--scope", "--quiet",
		"--collect", slice_arg, "--property=TimeoutStopSec=5s",
		"/bin/sh", "-c", cmd, NULL};
	sweets_spawn_detached_argv(compositor->processes, argv);
}

void sweets_session_reset_autostart(struct sweets_compositor *compositor,
	sweets_process_exit_func on_complete, void *data) {
	if (!session_slice_available(compositor)) {
		if (on_complete != NULL) {
			on_complete(data, 0);
		}
		return;
	}
	char slice[128];
	session_slice_name(compositor, slice, sizeof(slice));
	const char *argv[] = {"systemctl", "--user", "stop", slice, NULL};
	const struct sweets_spawn_options options = {
		.stdin_fd = -1,
		.on_exit = on_complete,
		.data = data,
	};
	if (sweets_process_spawn_argv(compositor->processes, argv, &options) ==
			NULL &&
		on_complete != NULL) {
		on_complete(data, -1);
	}
}

void sweets_session_start(struct sweets_compositor *compositor) {
	if (!session_is_real(compositor)) {
		return;
	}
	struct sweets_session_plan plan = session_plan_for(compositor);

	if (plan.sync_systemd) {
		wlr_log(WLR_INFO,
			"session integration: requesting D-Bus/systemd "
			"activation "
			"env sync, session target start, and portal refresh "
			"(WAYLAND_DISPLAY=%s)",
			compositor->socket);
		sweets_spawn_detached(compositor->processes,
			"dbus-update-activation-environment "
			"--systemd " SWEETS_SESSION_ENV_VARS
			" && systemctl --user start "
			"--no-block " SWEETS_SESSION_TARGET
			" && systemctl --user try-restart "
			"--no-block " SWEETS_SESSION_PORTAL_UNITS);
	} else if (plan.sync_activation) {
		wlr_log(WLR_INFO,
			"session integration: requesting D-Bus activation env "
			"sync (WAYLAND_DISPLAY=%s)",
			compositor->socket);
		const char *argv[] = {"dbus-update-activation-environment",
			"WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP",
			"XDG_SESSION_TYPE", NULL};
		sweets_spawn_detached_argv(compositor->processes, argv);
	} else {
		wlr_log(WLR_INFO, "session integration: dbus activation "
				  "updater unavailable; "
				  "environment sync skipped");
	}

	if (plan.manage_target && !plan.sync_systemd) {
		wlr_log(WLR_INFO,
			"session integration: requesting session target start; "
			"portal refresh skipped without activation env sync");
		const char *start_argv[] = {"systemctl", "--user", "start",
			"--no-block", SWEETS_SESSION_TARGET, NULL};
		sweets_spawn_detached_argv(compositor->processes, start_argv);
	} else if (!plan.manage_target) {
		wlr_log(WLR_INFO, "session integration: systemd user manager "
				  "unavailable; "
				  "session target and portal refresh skipped");
	}
	if (!plan.use_scope) {
		wlr_log(WLR_INFO,
			"session integration: systemd scopes unavailable; "
			"exec_once uses direct spawning");
	}
}

void sweets_session_stop(struct sweets_compositor *compositor) {
	struct sweets_session_plan plan = session_plan_for(compositor);
	if (!plan.manage_target) {
		return;
	}
	if (plan.use_scope) {
		char slice[128];
		session_slice_name(compositor, slice, sizeof(slice));
		const char *argv[] = {"systemctl", "--user", "stop",
			"--no-block", slice, SWEETS_SESSION_TARGET, NULL};
		sweets_spawn_detached_argv(compositor->processes, argv);
	} else {
		const char *argv[] = {"systemctl", "--user", "stop",
			"--no-block", SWEETS_SESSION_TARGET, NULL};
		sweets_spawn_detached_argv(compositor->processes, argv);
	}
}
