#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "anim/view/mode_cover.h"
#include "anim/view/move.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "input/seat/grab.h"
#include "ipc/event.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/placement/floating.h"
#include "output/output.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/close.h"
#include "shell/view/display_mode.h"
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

	sweets_mode_cover_forget_view(view);
	view->minimized = true;
	if (tiled) {
		sweets_view_snapshot_vacated_slot(view, workspace, false);
	}
	sweets_view_set_activated(view, false);
	sweets_txn_forget_view(view);
	sweets_anim_move_forget(view);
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

static struct sweets_workspace *restore_target_workspace(
	struct sweets_compositor *compositor) {
	if (sweets_special_workspace_visible(compositor)) {
		return sweets_special_workspace(compositor);
	}
	struct sweets_output *output = sweets_output_current(compositor);
	return output != NULL ? &output->workspaces[output->active_workspace]
			      : NULL;
}

static void relocate_to_workspace(struct sweets_compositor *compositor,
	struct sweets_view *view, struct sweets_workspace *target) {
	if (target == NULL || view->workspace == target) {
		return;
	}
	struct sweets_output *source_output = view->workspace->output;
	struct sweets_output *target_output = target->output;

	wl_list_remove(&view->link);
	view->workspace = target;
	wl_list_insert(&target->views, &view->link);
	sweets_workspace_reparent_view(view);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	sweets_view_workspace_admit(target, view);

	if (view->floating && target_output != NULL &&
		target_output != source_output) {
		sweets_layout_center_floating(view, target_output);
	}
}

static void restore(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	relocate_to_workspace(
		compositor, view, restore_target_workspace(compositor));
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
	sweets_ws_slide_prepare_view_mutation(view);
	if (minimized) {
		// A minimized window leaves layout and focus, so it leaves its
		// tabbed group too
		sweets_group_remove(view);
		minimize(view->compositor, view);
	} else {
		restore(view->compositor, view);
	}
	sweets_ipc_emit(view->compositor, SWEETS_IPC_EVENT_VIEW);
}

// Fold the most-recently-focused minimized view of a workspace into best
static struct sweets_view *fold_last_minimized(
	struct sweets_workspace *workspace, struct sweets_view *best) {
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
	// Search every workspace so a minimized window restores from anywhere
	struct sweets_view *best = NULL;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			best = fold_last_minimized(
				&output->workspaces[i], best);
		}
	}
	struct sweets_workspace *special = sweets_special_workspace(compositor);
	if (special != NULL) {
		best = fold_last_minimized(special, best);
	}
	if (best == NULL) {
		return false;
	}
	sweets_view_set_minimized(best, false);
	return true;
}
