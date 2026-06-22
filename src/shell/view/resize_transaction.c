#include "shell/view/resize_transaction.h"

#include <time.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/edges.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "shell/view/close.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_RESIZE_TIMEOUT_MS 200

struct frame_done_data {
	struct timespec when;
};

static void send_frame_done_iterator(
	struct wlr_scene_buffer *buffer, int sx, int sy, void *data) {
	struct frame_done_data *frame = data;
	struct wlr_scene_surface *surface =
		wlr_scene_surface_try_from_buffer(buffer);
	if (surface == NULL ||
		wl_list_empty(&surface->surface->current.frame_callback_list)) {
		return;
	}
	wlr_surface_send_frame_done(surface->surface, &frame->when);
}

static void send_hidden_frame_done(struct sweets_view *view) {
	struct frame_done_data frame = {0};
	clock_gettime(CLOCK_MONOTONIC, &frame.when);
	wlr_scene_node_for_each_buffer(
		&view->surface_tree->node, send_frame_done_iterator, &frame);
}

// Start resize only from a settled workspace
static bool workspace_ready_for_resize(struct sweets_workspace *workspace) {
	if (workspace == NULL ||
		sweets_close_snapshots_active(
			workspace->output->compositor, workspace)) {
		return false;
	}

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->floating &&
			(!view->revealed || view->pending_dirty ||
				view->staged_dirty ||
				view->transaction_waiting ||
				view->close_snapshot != NULL)) {
			return false;
		}
	}
	return true;
}

static void set_workspace_resizing(
	struct sweets_workspace *workspace, bool resizing) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->floating && view->revealed &&
			view->xdg_toplevel != NULL) {
			wlr_xdg_toplevel_set_resizing(
				view->xdg_toplevel, resizing);
		}
	}
}

bool sweets_resize_transaction_begin(struct sweets_view *view) {
	if (view->floating) {
		if (view->xdg_toplevel != NULL) {
			uint32_t tiled = WLR_EDGE_TOP | WLR_EDGE_BOTTOM |
					 WLR_EDGE_LEFT | WLR_EDGE_RIGHT;
			wlr_xdg_toplevel_set_tiled(view->xdg_toplevel, tiled);
			wlr_xdg_toplevel_set_resizing(view->xdg_toplevel, true);
		}
		return true;
	}

	struct sweets_compositor *compositor = view->compositor;
	if (compositor->resize_workspace != NULL ||
		!workspace_ready_for_resize(view->workspace)) {
		return false;
	}

	compositor->resize_workspace = view->workspace;
	compositor->resize_ending = false;
	set_workspace_resizing(view->workspace, true);
	return true;
}

void sweets_resize_transaction_stage(
	struct sweets_view *view, int x, int y, int content_w, int content_h) {
	if (view->workspace == NULL ||
		view->compositor->resize_workspace != view->workspace) {
		return;
	}

	view->resize_target_x = x;
	view->resize_target_y = y;
	view->resize_target_w = content_w;
	view->resize_target_h = content_h;
	view->resize_target_dirty = x != view->scene_tree->node.x ||
				    y != view->scene_tree->node.y ||
				    content_w != view->tile_w ||
				    content_h != view->tile_h;
}

static bool prepare_round(struct sweets_workspace *workspace) {
	bool changed = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->floating || !view->resize_target_dirty) {
			continue;
		}
		if (view->resize_target_x == view->scene_tree->node.x &&
			view->resize_target_y == view->scene_tree->node.y &&
			view->resize_target_w == view->tile_w &&
			view->resize_target_h == view->tile_h) {
			view->resize_target_dirty = false;
			continue;
		}
		view->pending_x = view->resize_target_x;
		view->pending_y = view->resize_target_y;
		view->pending_w = view->resize_target_w;
		view->pending_h = view->resize_target_h;
		view->pending_dirty = true;
		view->resize_pending = true;
		view->resize_target_dirty = false;
		changed = true;
	}
	return changed;
}

// Freeze visible tiled views while clients commit new sizes
static bool capture_workspace(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct wlr_scene_tree *snapshot =
		wlr_scene_tree_create(compositor->normal_tree);
	if (snapshot == NULL) {
		return false;
	}
	wlr_scene_node_set_enabled(&snapshot->node, false);

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->floating || !view->revealed) {
			continue;
		}
		if (sweets_scene_snapshot(&view->scene_tree->node, snapshot) ==
			NULL) {
			wlr_scene_node_destroy(&snapshot->node);
			return false;
		}
	}

	compositor->resize_snapshot = snapshot;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->floating && view->revealed) {
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, false);
		}
	}
	wlr_scene_node_set_enabled(&snapshot->node, true);
	return true;
}

static bool round_is_ready(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->resize_pending && view->resize_waiting) {
			return false;
		}
	}
	return true;
}

static bool has_queued_targets(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->resize_target_dirty) {
			return true;
		}
	}
	return false;
}

static void restore_live_views(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (compositor->resize_snapshot != NULL) {
		wlr_scene_node_destroy(&compositor->resize_snapshot->node);
		compositor->resize_snapshot = NULL;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->floating && view->revealed &&
			view->close_snapshot == NULL) {
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, true);
		}
	}
}

// Reveal the committed round and continue queued drag targets
static void apply_round(struct sweets_compositor *compositor) {
	struct sweets_workspace *workspace = compositor->resize_workspace;
	if (workspace == NULL) {
		return;
	}
	if (compositor->resize_timer != NULL) {
		wl_event_source_timer_update(compositor->resize_timer, -1);
	}

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->resize_pending) {
			continue;
		}
		sweets_layout_commit_geometry(view, view->pending_x,
			view->pending_y, view->pending_w, view->pending_h);
		view->pending_dirty = false;
		view->resize_pending = false;
		view->resize_waiting = false;
	}

	compositor->resize_transaction_active = false;
	restore_live_views(compositor, workspace);
	sweets_trace_reveal(
		"resize-transaction apply workspace=%p", (void *)workspace);

	if (has_queued_targets(workspace)) {
		if (compositor->resize_ending) {
			set_workspace_resizing(workspace, false);
		}
		sweets_resize_transaction_commit(compositor, workspace);
	} else if (compositor->resize_ending ||
		   compositor->seat->grab.mode != SWEETS_GRAB_RESIZE) {
		if (compositor->resize_ending) {
			set_workspace_resizing(workspace, false);
		}
		compositor->resize_workspace = NULL;
		compositor->resize_ending = false;
	}
}

static int handle_timeout(void *data) {
	struct sweets_compositor *compositor = data;
	wlr_log(WLR_DEBUG, "interactive resize transaction timed out");
	apply_round(compositor);
	return 0;
}

void sweets_resize_transaction_commit(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (workspace == NULL || compositor->resize_workspace != workspace ||
		compositor->resize_transaction_active ||
		!prepare_round(workspace)) {
		return;
	}

	if (!capture_workspace(compositor, workspace)) {
		wlr_log(WLR_ERROR,
			"failed to capture interactive resize snapshot");
	}

	compositor->resize_transaction_active = true;
	bool waiting = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->resize_pending) {
			continue;
		}
		if (view->pending_w == view->tile_w &&
			view->pending_h == view->tile_h) {
			view->resize_waiting = false;
			continue;
		}
		if (view->xdg_toplevel != NULL) {
			view->resize_serial =
				wlr_xdg_toplevel_set_size(view->xdg_toplevel,
					view->pending_w, view->pending_h);
		} else {
			int border = sweets_border_width(view);
			sweets_view_configure(view,
				(struct wlr_box){.x = view->pending_x + border,
					.y = view->pending_y + border,
					.width = view->pending_w,
					.height = view->pending_h});
		}
		view->resize_waiting = true;
		waiting = true;
		send_hidden_frame_done(view);
	}

	sweets_trace_reveal("resize-transaction commit workspace=%p waiting=%d",
		(void *)workspace, waiting);
	if (!waiting) {
		apply_round(compositor);
		return;
	}

	if (compositor->resize_timer == NULL) {
		compositor->resize_timer = wl_event_loop_add_timer(
			compositor->event_loop, handle_timeout, compositor);
	}
	if (compositor->resize_timer == NULL ||
		wl_event_source_timer_update(compositor->resize_timer,
			SWEETS_RESIZE_TIMEOUT_MS) < 0) {
		wlr_log(WLR_ERROR, "failed to arm interactive resize timer");
		apply_round(compositor);
	}
}

bool sweets_resize_transaction_handle_commit(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	if (!compositor->resize_transaction_active ||
		view->workspace != compositor->resize_workspace ||
		!view->resize_pending) {
		return false;
	}

	if (view->resize_waiting) {
		bool reached;
		if (view->xdg_toplevel != NULL) {
			struct wlr_xdg_surface *surface =
				view->xdg_toplevel->base;
			struct wlr_box geometry = surface->geometry;
			reached = surface->current.configure_serial ==
					  view->resize_serial &&
				  geometry.width >= view->pending_w &&
				  geometry.height >= view->pending_h;
		} else {
			struct wlr_box geometry = sweets_view_geometry(view);
			reached = geometry.width >= view->pending_w &&
				  geometry.height >= view->pending_h;
		}
		if (reached) {
			view->resize_waiting = false;
		} else {
			send_hidden_frame_done(view);
		}
	}

	if (round_is_ready(compositor->resize_workspace)) {
		apply_round(compositor);
	}
	return true;
}

void sweets_resize_transaction_end(struct sweets_view *view) {
	if (view->floating) {
		if (view->xdg_toplevel != NULL) {
			wlr_xdg_toplevel_set_resizing(
				view->xdg_toplevel, false);
			wlr_xdg_toplevel_set_tiled(
				view->xdg_toplevel, WLR_EDGE_NONE);
		}
		return;
	}

	struct sweets_compositor *compositor = view->compositor;
	struct sweets_workspace *workspace = compositor->resize_workspace;
	if (workspace == NULL) {
		return;
	}
	compositor->resize_ending = true;
	if (!compositor->resize_transaction_active) {
		set_workspace_resizing(workspace, false);
		sweets_resize_transaction_commit(compositor, workspace);
		if (!compositor->resize_transaction_active &&
			!has_queued_targets(workspace)) {
			compositor->resize_workspace = NULL;
			compositor->resize_ending = false;
		}
	}
}

void sweets_resize_transaction_cancel(struct sweets_compositor *compositor) {
	struct sweets_workspace *workspace = compositor->resize_workspace;
	if (workspace == NULL) {
		return;
	}
	if (compositor->resize_timer != NULL) {
		wl_event_source_timer_update(compositor->resize_timer, -1);
	}

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->resize_pending) {
			view->pending_dirty = false;
		}
		view->resize_target_dirty = false;
		view->resize_pending = false;
		view->resize_waiting = false;
		if (!view->floating && view->xdg_toplevel != NULL) {
			wlr_xdg_toplevel_set_resizing(
				view->xdg_toplevel, false);
		}
	}
	compositor->resize_transaction_active = false;
	compositor->resize_ending = false;
	restore_live_views(compositor, workspace);
	compositor->resize_workspace = NULL;
}

void sweets_resize_transaction_destroy(struct sweets_compositor *compositor) {
	sweets_resize_transaction_cancel(compositor);
	if (compositor->resize_timer != NULL) {
		wl_event_source_remove(compositor->resize_timer);
		compositor->resize_timer = NULL;
	}
}
