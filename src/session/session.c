#include "session/session.h"

#include <stdbool.h>
#include <stdlib.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "process/spawn.h"

#define SWEETS_SESSION_ENV_VARS                                                \
	"WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE"

#define SWEETS_SESSION_PORTAL_UNITS                                            \
	"xdg-desktop-portal.service xdg-desktop-portal-gtk.service "           \
	"xdg-desktop-portal-wlr.service"

static bool session_managed(void) {
	const char *flag = getenv("SWEETS_SESSION");
	return flag != NULL && flag[0] == '1' && flag[1] == '\0';
}

void sweets_session_start(struct sweets_compositor *compositor) {
	if (!session_managed()) {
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
	if (!session_managed()) {
		return;
	}
	sweets_spawn_detached(
		"command -v systemctl >/dev/null 2>&1 && "
		"systemctl --user stop --no-block sweets-session.target");
}
