#include "shell/xdg/construction.h"

#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/timing.h"
#include "scene/border.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"

static void attach_listener(struct wl_signal *signal,
	struct wl_listener *listener, wl_notify_func_t notify) {
	listener->notify = notify;
	wl_signal_add(signal, listener);
}

bool sweets_xdg_view_construct(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel,
	const struct sweets_view_impl *impl,
	const struct sweets_xdg_view_events *events) {
	struct sweets_view *view = calloc(1, sizeof(*view));
	if (view == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate xdg view");
		return false;
	}
	view->compositor = compositor;
	view->impl = impl;
	view->type = SWEETS_VIEW_XDG;
	view->xdg_toplevel = xdg_toplevel;
	view->surface = xdg_toplevel->base->surface;
	view->stack_weight = 1.0;
	view->grid_weight = 1.0;
	sweets_timer_start(&view->created_at);
	events->created(view);

	view->scene_tree = wlr_scene_tree_create(compositor->normal_tree);
	if (view->scene_tree == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg view scene tree");
		free(view);
		return false;
	}
	view->scene_tree->node.data = view;
	wlr_scene_node_set_enabled(&view->scene_tree->node, false);

	view->surface_tree = wlr_scene_xdg_surface_create(
		view->scene_tree, xdg_toplevel->base);
	if (view->surface_tree == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg surface scene tree");
		goto fail;
	}
	if (!sweets_border_create(view)) {
		wlr_log(WLR_ERROR, "failed to create xdg view borders");
		goto fail;
	}
	if (!sweets_foreign_toplevel_create(view)) {
		goto fail;
	}

	attach_listener(&view->surface->events.map, &view->map, events->map);
	attach_listener(
		&view->surface->events.unmap, &view->unmap, events->unmap);
	attach_listener(
		&view->surface->events.commit, &view->commit, events->commit);
	attach_listener(
		&xdg_toplevel->events.destroy, &view->destroy, events->destroy);
	attach_listener(&xdg_toplevel->base->events.new_popup, &view->new_popup,
		events->new_popup);
	attach_listener(&xdg_toplevel->events.request_move, &view->request_move,
		events->request_move);
	attach_listener(&xdg_toplevel->events.request_resize,
		&view->request_resize, events->request_resize);
	attach_listener(&xdg_toplevel->events.request_fullscreen,
		&view->request_fullscreen, events->request_fullscreen);

	// Publish only after every fallible construction step
	xdg_toplevel->base->data = view->surface_tree;
	return true;

fail:
	wlr_scene_node_destroy(&view->scene_tree->node);
	free(view);
	return false;
}
