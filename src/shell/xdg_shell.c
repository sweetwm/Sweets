#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor.h"
#include "shell/view.h"
#include "shell/xdg_shell.h"

#define SWEETS_XDG_SHELL_VERSION 6

struct sweets_popup {
	struct wlr_xdg_popup *xdg_popup;
	struct wl_listener commit;
	struct wl_listener destroy;
};

static void popup_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_popup *popup = wl_container_of(listener, popup, commit);
	if (popup->xdg_popup->base->initial_commit) {
		wlr_xdg_surface_schedule_configure(popup->xdg_popup->base);
	}
}

static void popup_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_popup *popup = wl_container_of(listener, popup, destroy);
	wl_list_remove(&popup->commit.link);
	wl_list_remove(&popup->destroy.link);
	free(popup);
}

static void handle_new_toplevel(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, new_xdg_toplevel);
	struct wlr_xdg_toplevel *xdg_toplevel = data;
	sweets_view_create(compositor, xdg_toplevel);
}

static void handle_new_popup(struct wl_listener *listener, void *data) {
	struct wlr_xdg_popup *xdg_popup = data;

	// Anchor the popup under its parent's scene tree
	struct wlr_xdg_surface *parent =
		wlr_xdg_surface_try_from_wlr_surface(xdg_popup->parent);
	if (parent == NULL) {
		wlr_log(WLR_ERROR, "popup has no xdg parent surface");
		return;
	}
	struct wlr_scene_tree *parent_tree = parent->data;
	if (parent_tree == NULL) {
		wlr_log(WLR_ERROR, "popup parent has no scene tree");
		return;
	}

	struct sweets_popup *popup = calloc(1, sizeof(*popup));
	if (popup == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate popup");
		return;
	}
	popup->xdg_popup = xdg_popup;
	xdg_popup->base->data =
		wlr_scene_xdg_surface_create(parent_tree, xdg_popup->base);

	popup->commit.notify = popup_handle_commit;
	wl_signal_add(&xdg_popup->base->surface->events.commit, &popup->commit);
	popup->destroy.notify = popup_handle_destroy;
	wl_signal_add(&xdg_popup->events.destroy, &popup->destroy);
}

bool sweets_xdg_shell_init(struct sweets_compositor *compositor) {
	compositor->xdg_shell = wlr_xdg_shell_create(
		compositor->wl_display, SWEETS_XDG_SHELL_VERSION);
	if (compositor->xdg_shell == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg_shell");
		return false;
	}

	compositor->new_xdg_toplevel.notify = handle_new_toplevel;
	wl_signal_add(&compositor->xdg_shell->events.new_toplevel,
		&compositor->new_xdg_toplevel);
	compositor->new_xdg_popup.notify = handle_new_popup;
	wl_signal_add(&compositor->xdg_shell->events.new_popup,
		&compositor->new_xdg_popup);
	return true;
}

void sweets_xdg_shell_finish(struct sweets_compositor *compositor) {
	if (compositor->xdg_shell == NULL) {
		return;
	}
	wl_list_remove(&compositor->new_xdg_toplevel.link);
	wl_list_remove(&compositor->new_xdg_popup.link);
}
