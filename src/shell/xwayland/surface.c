#include <math.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>
#include <wlr/xwayland.h>

#include "anim/view/move.h"
#include "anim/view/open.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "layout/placement/floating.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/display_mode.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "shell/xwayland/view_internal.h"
#include "workspace/workspace.h"

static void xwl_place_floating(struct sweets_xwayland_view *xwl) {
	struct sweets_view *view = &xwl->base;
	struct sweets_output *output = view->workspace->output;
	// Managed views tag their xsurface->data; unmanaged parents stay NULL
	struct sweets_view *parent = xwl->xsurface->parent != NULL
					     ? xwl->xsurface->parent->data
					     : NULL;
	if (parent == NULL || parent->workspace == NULL) {
		sweets_layout_center_floating(view, output);
		return;
	}
	struct wlr_box pgeo = sweets_view_geometry(parent);
	struct wlr_box anchor = {
		.x = parent->scene_tree->node.x,
		.y = parent->scene_tree->node.y,
		.width = pgeo.width,
		.height = pgeo.height,
	};
	sweets_layout_center_floating_on(view, output, anchor);
}

void sweets_xwayland_view_map(struct sweets_xwayland_view *xwl) {
	struct sweets_view *view = &xwl->base;
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	if (xwl->mapped) {
		return;
	}
	xwl->mapped = true;

	// Capture the client's requested initial state before configuring its
	// tile
	bool want_fullscreen = xs->fullscreen;
	bool want_maximized = xs->maximized_horz && xs->maximized_vert;
	view->undecorated =
		(xs->decorations &
			WLR_XWAYLAND_SURFACE_DECORATIONS_NO_BORDER) != 0;

	view->surface_tree =
		wlr_scene_subsurface_tree_create(view->scene_tree, xs->surface);
	if (view->surface_tree == NULL) {
		wlr_log(WLR_ERROR, "failed to create xwayland surface tree");
		xwl->mapped = false;
		return;
	}

	view->floating = sweets_xwayland_view_wants_float(xs);
	if (view->floating) {
		wlr_scene_node_reparent(
			&view->scene_tree->node, view->compositor->float_tree);
	}
	sweets_view_map_common(view);

	if (view->floating && view->workspace != NULL && view->saved_w == 0) {
		xwl_place_floating(xwl);
		sweets_border_set_content(view, xs->width, xs->height);
		int border = sweets_border_width(view);
		wlr_xwayland_surface_configure(xs,
			(int16_t)(view->scene_tree->node.x + border),
			(int16_t)(view->scene_tree->node.y + border), xs->width,
			xs->height);
	}

	wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	view->revealed = true;
	sweets_view_sync_focus_borders(view->workspace);

	if (want_fullscreen) {
		sweets_view_set_fullscreen(view, true);
	} else if (want_maximized) {
		sweets_view_set_mode(view, SWEETS_VIEW_MAXIMIZED);
	}
	sweets_xwayland_view_update_urgency(xwl);
	if (!view->open_anim.active) {
		sweets_anim_open_begin(view);
	}
}

void sweets_xwayland_view_handle_map(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl = wl_container_of(listener, xwl, map);
	sweets_xwayland_view_map(xwl);
}

void sweets_xwayland_view_unmap(struct sweets_xwayland_view *xwl) {
	struct sweets_view *view = &xwl->base;
	if (!xwl->mapped) {
		return;
	}
	xwl->mapped = false;
	sweets_view_unmap_common(view);

	if (view->surface_tree != NULL) {
		wlr_scene_node_destroy(&view->surface_tree->node);
		view->surface_tree = NULL;
	}
}

void sweets_xwayland_view_handle_unmap(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, unmap);
	sweets_xwayland_view_unmap(xwl);
}

static bool view_on_fractional_output(struct sweets_view *view) {
	if (view->workspace == NULL || view->workspace->output == NULL) {
		return false;
	}
	float scale = view->workspace->output->wlr_output->scale;
	return scale != truncf(scale);
}

static void force_full_redraw(struct sweets_view *view) {
	wlr_scene_node_set_enabled(&view->surface_tree->node, false);
	wlr_scene_node_set_enabled(&view->surface_tree->node, true);
}

void sweets_xwayland_view_handle_commit(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, commit);
	struct sweets_view *view = &xwl->base;
	if (!xwl->mapped) {
		return;
	}
	struct wlr_xwayland_surface *xs = xwl->xsurface;

	if (sweets_txn_notify_ready(view)) {
		return;
	}
	if (view->surface_tree != NULL && view_on_fractional_output(view)) {
		force_full_redraw(view);
	}
	if (view->floating && view->mode == SWEETS_VIEW_NORMAL) {
		sweets_border_set_content(view, xs->width, xs->height);
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);
	} else if (view->tile_w > 0 && view->tile_h > 0) {
		sweets_border_set_content(view, view->tile_w, view->tile_h);
		if (xs->width <= view->tile_w && xs->height <= view->tile_h) {
			wlr_scene_subsurface_tree_set_clip(
				&view->surface_tree->node, NULL);
		}
	}
	// Commits reset logical geometry; restore any transient visual box
	sweets_anim_move_reapply(view);
	sweets_ws_slide_reclip(view);
}

void sweets_xwayland_view_associate(struct sweets_xwayland_view *xwl) {
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	xwl->base.surface = xs->surface;
	xwl->map.notify = sweets_xwayland_view_handle_map;
	wl_signal_add(&xs->surface->events.map, &xwl->map);
	xwl->unmap.notify = sweets_xwayland_view_handle_unmap;
	wl_signal_add(&xs->surface->events.unmap, &xwl->unmap);
	xwl->commit.notify = sweets_xwayland_view_handle_commit;
	wl_signal_add(&xs->surface->events.commit, &xwl->commit);
}

void sweets_xwayland_view_handle_associate(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, associate);
	sweets_xwayland_view_associate(xwl);
}

void sweets_xwayland_view_handle_dissociate(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, dissociate);
	wl_list_remove(&xwl->map.link);
	wl_list_remove(&xwl->unmap.link);
	wl_list_remove(&xwl->commit.link);
	xwl->base.surface = NULL;
}
