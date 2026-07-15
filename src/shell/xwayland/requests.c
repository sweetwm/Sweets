#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/xwayland.h>
#include <xcb/xcb_icccm.h>

#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "layout/layout.h"
#include "scene/border.h"
#include "shell/view/display_mode.h"
#include "shell/view/view.h"
#include "shell/xwayland/unmanaged.h"
#include "shell/xwayland/view_internal.h"

// Dialogs, transients, and fixed-size windows float instead of tiling
bool sweets_xwayland_view_wants_float(struct wlr_xwayland_surface *xs) {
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

void sweets_xwayland_view_update_urgency(struct sweets_xwayland_view *xwl) {
	struct wlr_xwayland_surface *xs = xwl->xsurface;
	bool urgent = xs->demands_attention ||
		      (xs->hints != NULL &&
			      (xs->hints->flags & XCB_ICCCM_WM_HINT_X_URGENCY));
	sweets_view_set_urgent(&xwl->base, urgent);
}

void sweets_xwayland_view_handle_request_configure(
	struct wl_listener *listener, void *data) {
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
		sweets_ws_slide_prepare_view_mutation(view);
		int border = sweets_border_width(view);
		wlr_scene_node_set_position(&view->scene_tree->node,
			event->x - border, event->y - border);
		wlr_xwayland_surface_configure(
			xs, event->x, event->y, event->width, event->height);
		sweets_border_set_content(view, event->width, event->height);
	}
}

void sweets_xwayland_view_handle_request_activate(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_activate);
	if (!xwl->mapped) {
		return;
	}
	sweets_view_request_activate(&xwl->base);
}

void sweets_xwayland_view_handle_request_fullscreen(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_fullscreen);
	if (!xwl->mapped) {
		return;
	}
	sweets_view_set_fullscreen(&xwl->base, xwl->xsurface->fullscreen);
}

void sweets_xwayland_view_handle_request_maximize(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_maximize);
	struct sweets_view *view = &xwl->base;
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

void sweets_xwayland_view_handle_request_demands_attention(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, request_demands_attention);
	if (xwl->mapped) {
		sweets_xwayland_view_update_urgency(xwl);
	}
}

void sweets_xwayland_view_handle_set_hints(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, set_hints);
	if (xwl->mapped) {
		sweets_xwayland_view_update_urgency(xwl);
	}
}

void sweets_xwayland_view_handle_set_decorations(
	struct wl_listener *listener, void *data) {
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

void sweets_xwayland_view_handle_set_override_redirect(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_view *xwl =
		wl_container_of(listener, xwl, set_override_redirect);
	struct sweets_compositor *compositor = xwl->base.compositor;
	struct wlr_xwayland_surface *xs = xwl->xsurface;

	// Adopt the same xsurface as unmanaged after dropping this
	// representation
	bool mapped = xs->surface != NULL && xs->surface->mapped;
	if (mapped) {
		sweets_xwayland_view_unmap(xwl);
	}
	sweets_xwayland_view_destroy(xwl);
	sweets_xwayland_unmanaged_create(compositor, xs, mapped);
}
