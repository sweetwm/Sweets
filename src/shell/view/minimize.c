#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "input/seat/grab.h"
#include "ipc/event.h"
#include "layout/layout.h"
#include "output/output.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/close.h"
#include "shell/view/minimize.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static void refocus_after_minimize(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	struct sweets_view *next =
		sweets_view_workspace_mru(view->workspace, view);
	if (next != NULL && !next->minimized &&
		sweets_view_accepts_auto_focus(next)) {
		sweets_view_focus(next);
		return;
	}
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
}

static void minimize(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	bool was_focused = sweets_view_focused(compositor) == view;

	sweets_resize_grab_abort(compositor);
	sweets_grab_cancel_view(compositor->seat, view);

	struct sweets_workspace *workspace = view->workspace;
	bool tiled = !view->floating && view->mode == SWEETS_VIEW_NORMAL;

	view->minimized = true;
	if (tiled) {
		sweets_view_snapshot_vacated_slot(view, workspace);
	}
	sweets_view_set_activated(view, false);
	sweets_txn_forget_view(view);
	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	view->revealed = false;

	if (was_focused) {
		refocus_after_minimize(compositor, view);
	}
	sweets_layout_arrange(compositor);
	if (tiled) {
		sweets_close_snapshots_maybe_finish(compositor, workspace);
	}
	sweets_foreign_toplevel_update_state(view);
}

static void restore(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	view->minimized = false;
	bool visible = sweets_workspace_is_visible(view->workspace);
	bool tiled = !view->floating && view->mode == SWEETS_VIEW_NORMAL;

	sweets_foreign_toplevel_update_state(view);

	if (tiled) {
		sweets_layout_arrange(compositor);
	} else {
		view->revealed = true;
		wlr_scene_node_set_enabled(&view->scene_tree->node, visible);
		sweets_layout_arrange(compositor);
	}

	if (visible && !sweets_session_lock_active(compositor) &&
		sweets_view_accepts_auto_focus(view)) {
		sweets_view_focus(view);
	}
}

void sweets_view_set_minimized(struct sweets_view *view, bool minimized) {
	if (view == NULL || view->workspace == NULL ||
		view->minimized == minimized) {
		return;
	}
	if (minimized) {
		minimize(view->compositor, view);
	} else {
		restore(view->compositor, view);
	}
	sweets_ipc_emit(view->compositor, SWEETS_IPC_EVENT_VIEW);
}

static struct sweets_view *last_minimized_in(
	struct sweets_workspace *workspace) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->minimized) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

bool sweets_view_restore_last_minimized(struct sweets_compositor *compositor) {
	struct sweets_workspace *workspace = NULL;
	if (sweets_special_workspace_visible(compositor)) {
		workspace = sweets_special_workspace(compositor);
	} else {
		struct sweets_output *output =
			sweets_output_current(compositor);
		if (output != NULL) {
			workspace =
				&output->workspaces[output->active_workspace];
		}
	}
	if (workspace == NULL) {
		return false;
	}
	struct sweets_view *best = last_minimized_in(workspace);
	if (best == NULL) {
		return false;
	}
	sweets_view_set_minimized(best, false);
	return true;
}
