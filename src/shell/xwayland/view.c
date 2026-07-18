#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>
#include <wlr/util/log.h>
#include <wlr/xwayland.h>

#include "anim/view/open.h"
#include "compositor/compositor.h"
#include "diagnostics/timing.h"
#include "input/seat/grab.h"
#include "scene/border.h"
#include "shell/navigation/restore.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/transaction_engine.h"
#include "shell/xwayland/server.h"
#include "shell/xwayland/view.h"
#include "shell/xwayland/view_internal.h"

// --- view operations ---

static void xwl_get_geometry(struct sweets_view *view, struct wlr_box *geo) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	// X surfaces have no CSD inset; the whole surface is content
	geo->x = 0;
	geo->y = 0;
	geo->width = xs->width;
	geo->height = xs->height;
}

static const char *xwl_get_app_id(struct sweets_view *view) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	// WM_CLASS instance is the lowercase app identifier
	return xs->instance != NULL ? xs->instance : xs->class;
}

static const char *xwl_get_title(struct sweets_view *view) {
	return xwl_from_view(view)->xsurface->title;
}

static void xwl_set_activated(struct sweets_view *view, bool activated) {
	wlr_xwayland_surface_activate(xwl_from_view(view)->xsurface, activated);
	// Push SetInputFocus now so Xwayland does not emit a stray FocusOut for
	// the just-activated window before our X11 messages land
	sweets_xwayland_flush(view->compositor);
}

// Keyboard-focus willingness from the ICCCM input model (see view.h)
static enum sweets_focus_intent xwl_focus_intent(struct sweets_view *view) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	switch (wlr_xwayland_surface_icccm_input_model(xs)) {
	case WLR_ICCCM_INPUT_MODEL_PASSIVE:
	case WLR_ICCCM_INPUT_MODEL_LOCAL:
		return SWEETS_FOCUS_ALWAYS;
	case WLR_ICCCM_INPUT_MODEL_GLOBAL:
		// Globally-active: assume normal/dialog windows want focus
		return wlr_xwayland_surface_has_window_type(
			       xs, WLR_XWAYLAND_NET_WM_WINDOW_TYPE_NORMAL) ||
				       wlr_xwayland_surface_has_window_type(xs,
					       WLR_XWAYLAND_NET_WM_WINDOW_TYPE_DIALOG)
			       ? SWEETS_FOCUS_LIKELY
			       : SWEETS_FOCUS_UNLIKELY;
	case WLR_ICCCM_INPUT_MODEL_NONE:
		return SWEETS_FOCUS_NEVER;
	}
	return SWEETS_FOCUS_ALWAYS;
}

static void xwl_set_fullscreen(struct sweets_view *view, bool fullscreen) {
	wlr_xwayland_surface_set_fullscreen(
		xwl_from_view(view)->xsurface, fullscreen);
}

static void xwl_set_tiled(struct sweets_view *view, uint32_t edges) {
	// X11 has no tiled state; maximized is the closest fit
	bool tiled = edges != WLR_EDGE_NONE;
	wlr_xwayland_surface_set_maximized(
		xwl_from_view(view)->xsurface, tiled, tiled);
}

static uint32_t xwl_configure(struct sweets_view *view, struct wlr_box box) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	// Immediate and position-carrying; no serial to return
	wlr_xwayland_surface_configure(xs, (int16_t)box.x, (int16_t)box.y,
		(uint16_t)box.width, (uint16_t)box.height);
	return 0;
}

static void xwl_close(struct sweets_view *view) {
	wlr_xwayland_surface_close(xwl_from_view(view)->xsurface);
}

static const struct sweets_view_impl xwayland_view_impl = {
	.get_geometry = xwl_get_geometry,
	.get_app_id = xwl_get_app_id,
	.get_title = xwl_get_title,
	.set_activated = xwl_set_activated,
	.set_fullscreen = xwl_set_fullscreen,
	.set_tiled = xwl_set_tiled,
	.configure = xwl_configure,
	.close = xwl_close,
	.focus_intent = xwl_focus_intent,
};

// --- lifecycle ---

void sweets_xwayland_view_destroy(struct sweets_xwayland_view *xwl) {
	struct sweets_view *view = &xwl->base;

	sweets_anim_open_forget(view);
	sweets_resize_grab_abort(view->compositor);
	sweets_grab_cancel_view(view->compositor->seat, view);
	sweets_view_slot_forget(view->compositor, view);
	if (view->workspace != NULL) {
		wl_list_remove(&view->link);
	}
	// dissociate normally ran first; clean up surface listeners otherwise
	if (view->surface != NULL) {
		wl_list_remove(&xwl->map.link);
		wl_list_remove(&xwl->unmap.link);
		wl_list_remove(&xwl->commit.link);
	}
	wl_list_remove(&xwl->associate.link);
	wl_list_remove(&xwl->dissociate.link);
	wl_list_remove(&xwl->destroy.link);
	wl_list_remove(&xwl->request_configure.link);
	wl_list_remove(&xwl->request_activate.link);
	wl_list_remove(&xwl->request_fullscreen.link);
	wl_list_remove(&xwl->request_maximize.link);
	wl_list_remove(&xwl->request_demands_attention.link);
	wl_list_remove(&xwl->set_hints.link);
	wl_list_remove(&xwl->set_decorations.link);
	wl_list_remove(&xwl->set_override_redirect.link);

	xwl->xsurface->data = NULL;
	sweets_txn_forget_view(view);
	sweets_view_remove_saved_buffer(view);
	wlr_scene_node_destroy(&view->scene_tree->node);
	free(xwl);
}

void sweets_xwayland_view_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, destroy);
	sweets_xwayland_view_destroy(xwl);
}

void sweets_xwayland_view_create(struct sweets_compositor *compositor,
	struct wlr_xwayland_surface *xsurface, bool mapped) {
	struct sweets_xwayland_view *xwl = calloc(1, sizeof(*xwl));
	if (xwl == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate xwayland view");
		return;
	}
	struct sweets_view *view = &xwl->base;
	view->compositor = compositor;
	view->impl = &xwayland_view_impl;
	view->type = SWEETS_VIEW_XWAYLAND;
	view->stack_weight = 1.0;
	view->grid_weight = 1.0;
	xwl->xsurface = xsurface;
	sweets_timer_start(&view->created_at);

	view->scene_tree = wlr_scene_tree_create(compositor->normal_tree);
	if (view->scene_tree == NULL) {
		wlr_log(WLR_ERROR, "failed to create xwayland scene tree");
		free(xwl);
		return;
	}
	view->scene_tree->node.data = view;
	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	if (!sweets_border_create(view)) {
		wlr_log(WLR_ERROR, "failed to create xwayland view borders");
		wlr_scene_node_destroy(&view->scene_tree->node);
		free(xwl);
		return;
	}

	xwl->associate.notify = sweets_xwayland_view_handle_associate;
	wl_signal_add(&xsurface->events.associate, &xwl->associate);
	xwl->dissociate.notify = sweets_xwayland_view_handle_dissociate;
	wl_signal_add(&xsurface->events.dissociate, &xwl->dissociate);
	xwl->destroy.notify = sweets_xwayland_view_handle_destroy;
	wl_signal_add(&xsurface->events.destroy, &xwl->destroy);
	xwl->request_configure.notify =
		sweets_xwayland_view_handle_request_configure;
	wl_signal_add(
		&xsurface->events.request_configure, &xwl->request_configure);
	xwl->request_activate.notify =
		sweets_xwayland_view_handle_request_activate;
	wl_signal_add(
		&xsurface->events.request_activate, &xwl->request_activate);
	xwl->request_fullscreen.notify =
		sweets_xwayland_view_handle_request_fullscreen;
	wl_signal_add(
		&xsurface->events.request_fullscreen, &xwl->request_fullscreen);
	xwl->request_maximize.notify =
		sweets_xwayland_view_handle_request_maximize;
	wl_signal_add(
		&xsurface->events.request_maximize, &xwl->request_maximize);
	xwl->request_demands_attention.notify =
		sweets_xwayland_view_handle_request_demands_attention;
	wl_signal_add(&xsurface->events.request_demands_attention,
		&xwl->request_demands_attention);
	xwl->set_hints.notify = sweets_xwayland_view_handle_set_hints;
	wl_signal_add(&xsurface->events.set_hints, &xwl->set_hints);
	xwl->set_decorations.notify =
		sweets_xwayland_view_handle_set_decorations;
	wl_signal_add(&xsurface->events.set_decorations, &xwl->set_decorations);
	xwl->set_override_redirect.notify =
		sweets_xwayland_view_handle_set_override_redirect;
	wl_signal_add(&xsurface->events.set_override_redirect,
		&xwl->set_override_redirect);

	// Publish only after construction and listener wiring succeed
	xsurface->data = view;

	// On an override-redirect transition the surface is already associated
	// (and possibly mapped); replay those steps the normal flow would emit
	if (xsurface->surface != NULL) {
		sweets_xwayland_view_associate(xwl);
	}
	if (mapped) {
		sweets_xwayland_view_map(xwl);
	}
}
