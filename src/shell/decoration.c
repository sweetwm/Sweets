#include <stdlib.h>
#include <wlr/types/wlr_xdg_decoration_v1.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "sweets/decoration.h"
#include "sweets/server.h"

// Per-decoration state
struct sweets_decoration {
	struct wlr_xdg_toplevel_decoration_v1 *decoration;
	struct wl_listener surface_commit;
	struct wl_listener request_mode;
	struct wl_listener destroy;
};

// Force server-side decorations
static void apply_server_side(struct sweets_decoration *deco) {
	if (!deco->decoration->toplevel->base->initialized) {
		return;
	}
	wlr_xdg_toplevel_decoration_v1_set_mode(deco->decoration,
		WLR_XDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE);
}

// The decoration is bound before the surface's initial commit, so the reliable
// moment to assert the mode is that first commit
static void decoration_handle_surface_commit(
	struct wl_listener *listener, void *data) {
	struct sweets_decoration *deco =
		wl_container_of(listener, deco, surface_commit);
	if (deco->decoration->toplevel->base->initial_commit) {
		apply_server_side(deco);
	}
}

// A client may renegotiate after mapping; keep forcing server-side
static void decoration_handle_request_mode(
	struct wl_listener *listener, void *data) {
	struct sweets_decoration *deco =
		wl_container_of(listener, deco, request_mode);
	apply_server_side(deco);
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

	// Covers the rare case where the surface is already initialized
	apply_server_side(deco);
}

bool sweets_decoration_init(struct sweets_server *server) {
	server->xdg_decoration_manager =
		wlr_xdg_decoration_manager_v1_create(server->wl_display);
	if (server->xdg_decoration_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-decoration manager");
		return false;
	}

	server->new_toplevel_decoration.notify = handle_new_toplevel_decoration;
	wl_signal_add(
		&server->xdg_decoration_manager->events.new_toplevel_decoration,
		&server->new_toplevel_decoration);
	return true;
}

void sweets_decoration_finish(struct sweets_server *server) {
	if (server->xdg_decoration_manager == NULL) {
		return;
	}
	wl_list_remove(&server->new_toplevel_decoration.link);
}
