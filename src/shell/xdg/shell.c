#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "shell/xdg/protocols.h"
#include "shell/xdg/view.h"

#define SWEETS_XDG_SHELL_VERSION 6

static void handle_new_toplevel(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, new_xdg_toplevel);
	struct wlr_xdg_toplevel *xdg_toplevel = data;
	if (!sweets_xdg_view_create(compositor, xdg_toplevel)) {
		wl_client_post_no_memory(
			wl_resource_get_client(xdg_toplevel->resource));
	}
}

bool sweets_xdg_shell_init(struct sweets_compositor *compositor) {
	compositor->xdg_shell = wlr_xdg_shell_create(
		compositor->wl_display, SWEETS_XDG_SHELL_VERSION);
	if (compositor->xdg_shell == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg_shell");
		return false;
	}

	// Popups are adopted by their parent toplevel or layer surface
	compositor->new_xdg_toplevel.notify = handle_new_toplevel;
	wl_signal_add(&compositor->xdg_shell->events.new_toplevel,
		&compositor->new_xdg_toplevel);
	return true;
}

void sweets_xdg_shell_finish(struct sweets_compositor *compositor) {
	if (compositor->xdg_shell == NULL) {
		return;
	}
	wl_list_remove(&compositor->new_xdg_toplevel.link);
}
