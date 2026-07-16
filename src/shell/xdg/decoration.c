#include <stdlib.h>
#include <wlr/types/wlr_server_decoration.h>
#include <wlr/types/wlr_xdg_decoration_v1.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "shell/xdg/decoration.h"

// Per-decoration state
struct sweets_decoration {
	struct wlr_xdg_toplevel_decoration_v1 *decoration;
	struct wl_listener surface_commit;
	struct wl_listener request_mode;
	struct wl_listener destroy;
};

// Force compositor-side decorations
static void apply_server_side(
	struct wlr_xdg_toplevel_decoration_v1 *decoration) {
	if (!decoration->toplevel->base->initialized ||
		decoration->scheduled_mode ==
			WLR_XDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE) {
		return;
	}
	wlr_xdg_toplevel_decoration_v1_set_mode(
		decoration, WLR_XDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE);
}

// Assert the mode on the initial commit (the reliable moment)
static void decoration_handle_surface_commit(
	struct wl_listener *listener, void *data) {
	struct sweets_decoration *deco =
		wl_container_of(listener, deco, surface_commit);
	if (deco->decoration->toplevel->base->initial_commit) {
		apply_server_side(deco->decoration);
	}
}

// A client may renegotiate after mapping; keep forcing compositor-side
static void decoration_handle_request_mode(
	struct wl_listener *listener, void *data) {
	struct sweets_decoration *deco =
		wl_container_of(listener, deco, request_mode);
	apply_server_side(deco->decoration);
}

static void decoration_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_decoration *deco =
		wl_container_of(listener, deco, destroy);
	wl_list_remove(&deco->surface_commit.link);
	wl_list_remove(&deco->request_mode.link);
	wl_list_remove(&deco->destroy.link);
	free(deco);
}

static void handle_new_toplevel_decoration(
	struct wl_listener *listener, void *data) {
	struct wlr_xdg_toplevel_decoration_v1 *decoration = data;

	struct sweets_decoration *deco = calloc(1, sizeof(*deco));
	if (deco == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate decoration");
		return;
	}
	deco->decoration = decoration;

	deco->surface_commit.notify = decoration_handle_surface_commit;
	wl_signal_add(&decoration->toplevel->base->surface->events.commit,
		&deco->surface_commit);
	deco->request_mode.notify = decoration_handle_request_mode;
	wl_signal_add(&decoration->events.request_mode, &deco->request_mode);
	deco->destroy.notify = decoration_handle_destroy;
	wl_signal_add(&decoration->events.destroy, &deco->destroy);

	// In case the surface is already initialized
	apply_server_side(deco->decoration);
}

void sweets_decoration_apply_for_toplevel(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *toplevel) {
	if (compositor->xdg_decoration_manager == NULL || toplevel == NULL) {
		return;
	}

	struct wlr_xdg_toplevel_decoration_v1 *decoration;
	wl_list_for_each (decoration,
		&compositor->xdg_decoration_manager->decorations, link) {
		if (decoration->toplevel == toplevel) {
			apply_server_side(decoration);
			return;
		}
	}
}

bool sweets_decoration_init(struct sweets_compositor *compositor) {
	compositor->xdg_decoration_manager =
		wlr_xdg_decoration_manager_v1_create(compositor->wl_display);
	if (compositor->xdg_decoration_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-decoration manager");
		return false;
	}

	compositor->new_toplevel_decoration.notify =
		handle_new_toplevel_decoration;
	wl_signal_add(&compositor->xdg_decoration_manager->events
			      .new_toplevel_decoration,
		&compositor->new_toplevel_decoration);

	// KDE server-decoration
	struct wlr_server_decoration_manager *kde_decoration =
		wlr_server_decoration_manager_create(compositor->wl_display);
	if (kde_decoration == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create server-decoration manager");
		return false;
	}
	wlr_server_decoration_manager_set_default_mode(
		kde_decoration, WLR_SERVER_DECORATION_MANAGER_MODE_SERVER);
	return true;
}

void sweets_decoration_finish(struct sweets_compositor *compositor) {
	if (compositor->xdg_decoration_manager == NULL) {
		return;
	}
	wl_list_remove(&compositor->new_toplevel_decoration.link);
}
