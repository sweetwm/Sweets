#include "compositor/compositor.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <wlr/backend.h>
#include <wlr/util/log.h>

#include "config/config.h"
#include "diagnostics/timing.h"
#include "ipc/ipc.h"
#include "notify/config_error.h"
#include "process/startup.h"
#include "session/session.h"

bool sweets_compositor_start(struct sweets_compositor *compositor) {
	compositor->socket = wl_display_add_socket_auto(compositor->wl_display);
	if (compositor->socket == NULL) {
		wlr_log(WLR_ERROR, "failed to open wayland socket");
		return false;
	}

	if (!wlr_backend_start(compositor->backend)) {
		wlr_log(WLR_ERROR, "failed to start backend");
		return false;
	}
	if (setenv("WAYLAND_DISPLAY", compositor->socket, true) < 0) {
		wlr_log(WLR_ERROR, "failed to set WAYLAND_DISPLAY: %s",
			strerror(errno));
		return false;
	}
	wlr_log(WLR_INFO, "ready on WAYLAND_DISPLAY=%s in %.1f ms",
		compositor->socket,
		sweets_timer_elapsed_ms(&compositor->start_time));

	sweets_session_start(compositor);
	compositor->ipc = sweets_ipc_create(compositor);
	sweets_startup_run(compositor);
	sweets_config_error_notify(compositor);
	return true;
}

void sweets_compositor_run(struct sweets_compositor *compositor) {
	wl_display_run(compositor->wl_display);
}
