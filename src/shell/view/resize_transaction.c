#include "shell/view/resize_transaction.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "input/grab.h"
#include "output/output.h"
#include "shell/view/close.h"
#include "shell/view/resize_transaction_internal.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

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

void sweets_resize_set_workspace_resizing(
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
	sweets_resize_set_workspace_resizing(view->workspace, true);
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
		sweets_resize_set_workspace_resizing(workspace, false);
		sweets_resize_transaction_commit(compositor, workspace);
		if (!compositor->resize_transaction_active &&
			!sweets_resize_has_queued_targets(workspace)) {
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
	sweets_resize_restore_live_views(compositor, workspace);
	compositor->resize_workspace = NULL;
}

void sweets_resize_transaction_destroy(struct sweets_compositor *compositor) {
	sweets_resize_transaction_cancel(compositor);
	if (compositor->resize_timer != NULL) {
		wl_event_source_remove(compositor->resize_timer);
		compositor->resize_timer = NULL;
	}
}
