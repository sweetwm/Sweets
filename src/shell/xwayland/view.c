#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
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
#include "shell/xwayland/view.h"
#include "shell/xwayland/view_internal.h"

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
	view->impl = &sweets_xwayland_view_impl;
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
