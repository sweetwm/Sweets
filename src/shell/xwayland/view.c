#include <math.h>
#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>
#include <wlr/xwayland.h>
#include <xcb/xcb_icccm.h>

#include "compositor/compositor.h"
#include "diagnostics/timing.h"
#include "input/grab.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/display_mode.h"
#include "shell/view/resize_transaction.h"
#include "shell/view/view.h"
#include "shell/xwayland/server.h"
#include "shell/xwayland/unmanaged.h"
#include "shell/xwayland/view.h"
#include "shell/xwayland/view_internal.h"
#include "workspace/workspace.h"

static void xwl_destroy(struct sweets_xwayland_view *xwl);
static void handle_destroy(struct wl_listener *listener, void *data);

// Dialogs, transients, and fixed-size windows float instead of tiling
static bool xwl_wants_float(struct wlr_xwayland_surface *xs) {
	if (xs->modal || xs->parent != NULL) {
		return true;
	}
	if (wlr_xwayland_surface_has_window_type(
		    xs, WLR_XWAYLAND_NET_WM_WINDOW_TYPE_DIALOG) ||
		wlr_xwayland_surface_has_window_type(
			xs, WLR_XWAYLAND_NET_WM_WINDOW_TYPE_SPLASH) ||
		wlr_xwayland_surface_has_window_type(
			xs, WLR_XWAYLAND_NET_WM_WINDOW_TYPE_TOOLBAR) ||
		wlr_xwayland_surface_has_window_type(
			xs, WLR_XWAYLAND_NET_WM_WINDOW_TYPE_UTILITY)) {
		return true;
	}
	xcb_size_hints_t *hints = xs->size_hints;
	return hints != NULL && hints->min_width > 0 && hints->min_height > 0 &&
	       (hints->max_width == hints->min_width ||
		       hints->max_height == hints->min_height);
}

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

// Attention from either the ICCCM WM_HINTS urgency flag or the EWMH
// _NET_WM_STATE_DEMANDS_ATTENTION state
static void xwl_update_urgency(struct sweets_xwayland_view *xwl) {
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	bool urgent = xs->demands_attention ||
		      (xs->hints != NULL &&
			      (xs->hints->flags & XCB_ICCCM_WM_HINT_X_URGENCY));
	sweets_view_set_urgent(&xwl->base, urgent);
}

// --- lifecycle ---

static void xwl_map(struct sweets_xwayland_view *xwl) {
	struct sweets_view *view = &xwl->base;
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	if (xwl->mapped) {
		return;
	}
	xwl->mapped = true;

	// Capture the client's requested initial state now: once we configure
	// the window to its tile, wlroots re-derives these flags from its
	// geometry
	bool want_fullscreen = xs->fullscreen;
	bool want_maximized = xs->maximized_horz && xs->maximized_vert;
	// Respect a _MOTIF no-border request before the layout sizes the slot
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

	view->floating = xwl_wants_float(xs);
	if (view->floating) {
		wlr_scene_node_reparent(
			&view->scene_tree->node, view->compositor->float_tree);
	}

	// Tiled views are placed and revealed by arrange inside map_common
	sweets_view_map_common(view);

	if (view->floating && view->workspace != NULL) {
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
	sweets_border_set_focused(
		view, sweets_view_focused(view->compositor) == view);

	// Honor a window mapped already asking to be fullscreen or maximized
	if (want_fullscreen) {
		sweets_view_set_fullscreen(view, true);
	} else if (want_maximized) {
		sweets_view_set_mode(view, SWEETS_VIEW_MAXIMIZED);
	}

	// A window may map already demanding attention without taking focus
	xwl_update_urgency(xwl);
}

static void handle_map(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl = wl_container_of(listener, xwl, map);
	xwl_map(xwl);
}

static void xwl_unmap(struct sweets_xwayland_view *xwl) {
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

static void handle_unmap(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, unmap);
	xwl_unmap(xwl);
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

static void handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, commit);
	struct sweets_view *view = &xwl->base;
	if (!xwl->mapped) {
		return;
	}
	struct wlr_xwayland_surface *xs = xwl->xsurface;

	if (sweets_resize_transaction_handle_commit(view)) {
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
}

static void xwl_associate(struct sweets_xwayland_view *xwl) {
	struct wlr_xwayland_surface *xs = xwl->xsurface;

	xwl->base.surface = xs->surface;
	xwl->map.notify = handle_map;
	wl_signal_add(&xs->surface->events.map, &xwl->map);
	xwl->unmap.notify = handle_unmap;
	wl_signal_add(&xs->surface->events.unmap, &xwl->unmap);
	xwl->commit.notify = handle_commit;
	wl_signal_add(&xs->surface->events.commit, &xwl->commit);
}

static void handle_associate(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, associate);
	xwl_associate(xwl);
}

static void handle_dissociate(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, dissociate);
	wl_list_remove(&xwl->map.link);
	wl_list_remove(&xwl->unmap.link);
	wl_list_remove(&xwl->commit.link);
	xwl->base.surface = NULL;
}

static void handle_request_configure(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_configure);
	struct wlr_xwayland_surface_configure_event *event = data;
	struct sweets_view *view = &xwl->base;
	struct wlr_xwayland_surface *xs = xwl->xsurface;

	// Pre-map clients need an answer or they stay at placeholder geometry
	if (!xwl->mapped) {
		wlr_xwayland_surface_configure(
			xs, event->x, event->y, event->width, event->height);
		return;
	}
	// Honor floating move/resize; tiled geometry is owned by the layout
	if (view->floating && view->mode == SWEETS_VIEW_NORMAL) {
		int border = sweets_border_width(view);
		wlr_scene_node_set_position(&view->scene_tree->node,
			event->x - border, event->y - border);
		wlr_xwayland_surface_configure(
			xs, event->x, event->y, event->width, event->height);
		sweets_border_set_content(view, event->width, event->height);
	}
}

static void handle_request_activate(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_activate);
	if (!xwl->mapped) {
		return;
	}
	sweets_view_request_activate(&xwl->base);
}

static void handle_request_fullscreen(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_fullscreen);
	if (!xwl->mapped) {
		return;
	}
	sweets_view_set_fullscreen(&xwl->base, xwl->xsurface->fullscreen);
}

static void handle_request_maximize(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_maximize);
	struct sweets_view *view = &xwl->base;
	// Pre-map requests are honored at map; fullscreen owns the mode
	// meanwhile
	if (!xwl->mapped || view->mode == SWEETS_VIEW_FULLSCREEN) {
		return;
	}
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	bool maximized = xs->maximized_horz && xs->maximized_vert;
	if (maximized) {
		sweets_view_set_mode(view, SWEETS_VIEW_MAXIMIZED);
	} else if (view->mode == SWEETS_VIEW_MAXIMIZED) {
		sweets_view_set_mode(view, SWEETS_VIEW_NORMAL);
	}
}

static void handle_request_demands_attention(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_demands_attention);
	if (xwl->mapped) {
		xwl_update_urgency(xwl);
	}
}

static void handle_set_hints(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, set_hints);
	if (xwl->mapped) {
		xwl_update_urgency(xwl);
	}
}

static void handle_set_decorations(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, set_decorations);
	struct sweets_view *view = &xwl->base;
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	bool undecorated =
		(xs->decorations &
			WLR_XWAYLAND_SURFACE_DECORATIONS_NO_BORDER) != 0;
	if (!xwl->mapped || view->undecorated == undecorated) {
		return;
	}
	view->undecorated = undecorated;
	// The slot inset changed: re-tile, or redraw a floating window's border
	if (view->floating) {
		sweets_border_set_content(view, xs->width, xs->height);
	} else {
		sweets_layout_arrange(view->compositor);
	}
}

static void handle_set_override_redirect(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, set_override_redirect);
	struct sweets_compositor *compositor = xwl->base.compositor;
	struct wlr_xwayland_surface *xs = xwl->xsurface;

	// Tear down the managed representation and adopt the surface as
	// unmanaged on the same xsurface; xwl_destroy nulls xsurface->data
	bool mapped = xs->surface != NULL && xs->surface->mapped;
	if (mapped) {
		xwl_unmap(xwl);
	}
	xwl_destroy(xwl);
	// xwl is freed here on
	sweets_xwayland_unmanaged_create(compositor, xs, mapped);
}

static void xwl_destroy(struct sweets_xwayland_view *xwl) {
	struct sweets_view *view = &xwl->base;

	if (view->workspace == view->compositor->resize_workspace) {
		sweets_resize_transaction_cancel(view->compositor);
	}
	sweets_grab_cancel_view(view->compositor->seat, view);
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
	wlr_scene_node_destroy(&view->scene_tree->node);
	free(xwl);
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, destroy);
	xwl_destroy(xwl);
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
	xwl->xsurface = xsurface;
	xsurface->data = view;
	sweets_timer_start(&view->created_at);

	view->scene_tree = wlr_scene_tree_create(compositor->normal_tree);
	if (view->scene_tree == NULL) {
		wlr_log(WLR_ERROR, "failed to create xwayland scene tree");
		free(xwl);
		return;
	}
	view->scene_tree->node.data = view;
	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	sweets_border_create(view);

	xwl->associate.notify = handle_associate;
	wl_signal_add(&xsurface->events.associate, &xwl->associate);
	xwl->dissociate.notify = handle_dissociate;
	wl_signal_add(&xsurface->events.dissociate, &xwl->dissociate);
	xwl->destroy.notify = handle_destroy;
	wl_signal_add(&xsurface->events.destroy, &xwl->destroy);
	xwl->request_configure.notify = handle_request_configure;
	wl_signal_add(
		&xsurface->events.request_configure, &xwl->request_configure);
	xwl->request_activate.notify = handle_request_activate;
	wl_signal_add(
		&xsurface->events.request_activate, &xwl->request_activate);
	xwl->request_fullscreen.notify = handle_request_fullscreen;
	wl_signal_add(
		&xsurface->events.request_fullscreen, &xwl->request_fullscreen);
	xwl->request_maximize.notify = handle_request_maximize;
	wl_signal_add(
		&xsurface->events.request_maximize, &xwl->request_maximize);
	xwl->request_demands_attention.notify =
		handle_request_demands_attention;
	wl_signal_add(&xsurface->events.request_demands_attention,
		&xwl->request_demands_attention);
	xwl->set_hints.notify = handle_set_hints;
	wl_signal_add(&xsurface->events.set_hints, &xwl->set_hints);
	xwl->set_decorations.notify = handle_set_decorations;
	wl_signal_add(&xsurface->events.set_decorations, &xwl->set_decorations);
	xwl->set_override_redirect.notify = handle_set_override_redirect;
	wl_signal_add(&xsurface->events.set_override_redirect,
		&xwl->set_override_redirect);

	// On an override-redirect transition the surface is already associated
	// (and possibly mapped); replay those steps the normal flow would emit
	if (xsurface->surface != NULL) {
		xwl_associate(xwl);
	}
	if (mapped) {
		xwl_map(xwl);
	}
}
