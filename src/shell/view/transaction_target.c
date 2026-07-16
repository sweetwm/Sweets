#include "shell/view/transaction_target.h"

#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "shell/view/view.h"

bool sweets_txn_needs_resize(struct sweets_view *view) {
	return view->pending_w != view->tile_w ||
	       view->pending_h != view->tile_h;
}

bool sweets_txn_target_differs(
	struct sweets_view *view, int x, int y, int w, int h) {
	return x != view->pending_x || y != view->pending_y ||
	       w != view->pending_w || h != view->pending_h;
}

bool sweets_txn_target_reached(struct sweets_view *view) {
	struct wlr_box geometry = sweets_view_geometry(view);
	if (view->xdg_toplevel == NULL) {
		return geometry.width >= view->pending_w &&
		       geometry.height >= view->pending_h;
	}
	struct wlr_xdg_surface *xdg_surface = view->xdg_toplevel->base;
	struct wlr_surface *surface = xdg_surface->surface;
	return sweets_txn_xdg_commit_covers(
		xdg_surface->current.configure_serial, view->txn.serial,
		geometry.x, geometry.y, geometry.width, geometry.height,
		surface->current.width, surface->current.height,
		view->pending_w, view->pending_h, !view->revealed);
}

void sweets_txn_log_view_target(struct sweets_view *view, const char *event) {
	struct wlr_box geometry = sweets_view_geometry(view);
	const char *app_id = sweets_view_app_id(view);
	if (view->xdg_toplevel == NULL) {
		wlr_log(WLR_DEBUG,
			"%s: app=%s revealed=%d geometry=%dx%d target=%dx%d",
			event, app_id ? app_id : "(none)", view->revealed,
			geometry.width, geometry.height, view->pending_w,
			view->pending_h);
		return;
	}

	struct wlr_xdg_surface *xdg_surface = view->xdg_toplevel->base;
	struct wlr_surface *surface = xdg_surface->surface;
	wlr_log(WLR_DEBUG,
		"%s: app=%s revealed=%d serial=%u/%u geometry=%d,%d %dx%d "
		"surface=%dx%d target=%dx%d",
		event, app_id ? app_id : "(none)", view->revealed,
		xdg_surface->current.configure_serial, view->txn.serial,
		geometry.x, geometry.y, geometry.width, geometry.height,
		surface->current.width, surface->current.height,
		view->pending_w, view->pending_h);
}

void sweets_txn_log_waiting_targets(
	struct sweets_compositor *compositor, const char *event) {
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn.link) {
		if (view->txn.in_round && !view->txn.ready) {
			sweets_txn_log_view_target(view, event);
		}
	}
}
