#include "shell/view/transaction_engine.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "layout/layout.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_TXN_TIMEOUT_MS 200
#define SWEETS_TXN_MAX_WORKSPACES 16

static bool needs_resize(struct sweets_view *view) {
	return view->pending_w != view->tile_w ||
	       view->pending_h != view->tile_h;
}

// A revealed view already sitting in its target slot needs no transaction
static bool settled_in_slot(struct sweets_view *view) {
	return view->revealed && view->pending_x == view->scene_tree->node.x &&
	       view->pending_y == view->scene_tree->node.y &&
	       view->pending_w == view->tile_w &&
	       view->pending_h == view->tile_h;
}

void sweets_txn_stage(struct sweets_view *view, int x, int y, int w, int h) {
	bool changed = x != view->pending_x || y != view->pending_y ||
		       w != view->pending_w || h != view->pending_h;
	view->pending_x = x;
	view->pending_y = y;
	view->pending_w = w;
	view->pending_h = h;
	// A fresh target invalidates a prior configure/ready in the same round
	if (changed) {
		view->txn_configured = false;
		view->txn_ready = false;
	}
	if (view->txn_member) {
		return;
	}
	if (settled_in_slot(view)) {
		return;
	}
	view->txn_member = true;
	view->txn_configured = false;
	view->txn_ready = false;
	wl_list_insert(&view->compositor->txn_views, &view->txn_link);
}

static void send_configure(struct sweets_view *view) {
	int border = sweets_border_width(view);
	struct wlr_box box = {
		.x = view->pending_x + border,
		.y = view->pending_y + border,
		.width = view->pending_w,
		.height = view->pending_h,
	};
	view->txn_serial = sweets_view_configure(view, box);
	view->txn_configured = true;
	view->pending_dirty = true;
}

static void add_workspace(struct sweets_workspace **list, int *count,
	struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	for (int i = 0; i < *count; i++) {
		if (list[i] == workspace) {
			return;
		}
	}
	if (*count < SWEETS_TXN_MAX_WORKSPACES) {
		list[(*count)++] = workspace;
	}
}

static void txn_apply(struct sweets_compositor *compositor) {
	if (compositor->txn_timer != NULL) {
		wl_event_source_timer_update(compositor->txn_timer, -1);
	}

	struct sweets_workspace *workspaces[SWEETS_TXN_MAX_WORKSPACES];
	int workspace_count = 0;

	struct sweets_view *view, *tmp;
	wl_list_for_each_safe (view, tmp, &compositor->txn_views, txn_link) {
		add_workspace(workspaces, &workspace_count, view->workspace);
		sweets_layout_commit_geometry(view, view->pending_x,
			view->pending_y, view->pending_w, view->pending_h);
		view->pending_dirty = false;
		view->txn_configured = false;
		view->txn_ready = false;
		sweets_view_remove_saved_buffer(view);
		wl_list_remove(&view->txn_link);
		view->txn_member = false;
	}
	compositor->txn_active = false;

	// Geometry has landed; settle covers and release held close snapshots
	for (int i = 0; i < workspace_count; i++) {
		sweets_layout_apply_occlusion(workspaces[i]);
		sweets_close_snapshots_maybe_finish(compositor, workspaces[i]);
	}
	sweets_trace_reveal("txn apply workspaces=%d", workspace_count);
}

static bool all_ready(struct sweets_compositor *compositor) {
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (!view->txn_ready) {
			return false;
		}
	}
	return true;
}

static void txn_maybe_apply(struct sweets_compositor *compositor) {
	if (!compositor->txn_active) {
		return;
	}
	if (all_ready(compositor)) {
		txn_apply(compositor);
	}
}

static int handle_timeout(void *data) {
	struct sweets_compositor *compositor = data;
	wlr_log(WLR_DEBUG, "layout transaction timed out");
	txn_apply(compositor);
	return 0;
}

void sweets_txn_commit(struct sweets_compositor *compositor) {
	if (wl_list_empty(&compositor->txn_views)) {
		return;
	}

	size_t waiting = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (!needs_resize(view)) {
			// Position-only or already-sized: hold the move until
			// apply
			view->txn_ready = true;
			view->pending_dirty = false;
			continue;
		}
		if (view->txn_ready) {
			continue;
		}
		if (!view->txn_configured) {
			if (view->revealed &&
				!sweets_view_has_saved_buffer(view)) {
				sweets_view_save_buffer(view);
			}
			send_configure(view);
			sweets_view_send_frame_done(view);
		}
		waiting++;
	}

	compositor->txn_active = true;
	if (waiting == 0) {
		txn_apply(compositor);
		return;
	}

	if (compositor->txn_timer == NULL) {
		compositor->txn_timer = wl_event_loop_add_timer(
			compositor->event_loop, handle_timeout, compositor);
	}
	if (compositor->txn_timer == NULL ||
		wl_event_source_timer_update(
			compositor->txn_timer, SWEETS_TXN_TIMEOUT_MS) < 0) {
		wlr_log(WLR_ERROR, "failed to arm layout transaction timer");
		txn_apply(compositor);
	}
}

static bool reached_target(struct sweets_view *view) {
	if (view->xdg_toplevel != NULL) {
		struct wlr_xdg_surface *surface = view->xdg_toplevel->base;
		struct wlr_box geometry = surface->geometry;
		return surface->current.configure_serial == view->txn_serial &&
		       geometry.width >= view->pending_w &&
		       geometry.height >= view->pending_h;
	}
	struct wlr_box geometry = sweets_view_geometry(view);
	return geometry.width >= view->pending_w &&
	       geometry.height >= view->pending_h;
}

bool sweets_txn_notify_ready(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	if (!compositor->txn_active || !view->txn_member) {
		return false;
	}
	if (!view->txn_ready) {
		if (reached_target(view)) {
			view->txn_ready = true;
			view->pending_dirty = false;
		} else {
			// Keep a frozen client committing until its buffer
			// lands
			sweets_view_send_frame_done(view);
		}
	}
	txn_maybe_apply(compositor);
	return true;
}

void sweets_txn_forget_view(struct sweets_view *view) {
	if (!view->txn_member) {
		view->pending_dirty = false;
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	wl_list_remove(&view->txn_link);
	view->txn_member = false;
	view->txn_configured = false;
	view->txn_ready = false;
	view->pending_dirty = false;
	sweets_view_remove_saved_buffer(view);

	if (compositor->txn_active && wl_list_empty(&compositor->txn_views)) {
		if (compositor->txn_timer != NULL) {
			wl_event_source_timer_update(compositor->txn_timer, -1);
		}
		compositor->txn_active = false;
		return;
	}
	txn_maybe_apply(compositor);
}

void sweets_txn_destroy(struct sweets_compositor *compositor) {
	struct sweets_view *view, *tmp;
	wl_list_for_each_safe (view, tmp, &compositor->txn_views, txn_link) {
		wl_list_remove(&view->txn_link);
		view->txn_member = false;
		view->txn_configured = false;
		view->txn_ready = false;
		view->pending_dirty = false;
	}
	if (compositor->txn_timer != NULL) {
		wl_event_source_remove(compositor->txn_timer);
		compositor->txn_timer = NULL;
	}
	compositor->txn_active = false;
}
