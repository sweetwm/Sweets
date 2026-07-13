#include "shell/view/close_focus.h"

#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "output/output.h"
#include "scene/border.h"
#include "session/lock.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct sweets_close_focus_plan sweets_close_focus_prepare(
	struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_close_focus_plan plan = {0};
	plan.active = !view->close_requested &&
		      !sweets_session_lock_active(compositor) &&
		      sweets_view_focused(compositor) == view;
	if (!plan.active) {
		return plan;
	}
	if (view->workspace != NULL) {
		plan.target = sweets_view_workspace_mru(view->workspace, view);
	}
	const struct sweets_config *config = compositor->config;
	plan.defer_border =
		plan.target != NULL && view->revealed &&
		view->scene_tree->node.enabled && !view->floating &&
		view->mode == SWEETS_VIEW_NORMAL && !plan.target->floating &&
		plan.target->mode == SWEETS_VIEW_NORMAL &&
		(!config->anim_enabled || !config->anim_window_move_enabled ||
			config->anim_window_move_ms <= 0);
	if (view->revealed && !plan.defer_border) {
		// Animated closes hand the border to the survivor immediately
		sweets_border_set_focused(view, false);
	}
	return plan;
}

void sweets_close_focus_apply(struct sweets_compositor *compositor,
	struct sweets_close_focus_plan plan) {
	if (!plan.active) {
		return;
	}
	if (plan.target != NULL &&
		sweets_view_accepts_auto_focus(plan.target)) {
		sweets_view_focus(plan.target);
		if (plan.defer_border) {
			sweets_border_set_focused(plan.target, false);
		}
		return;
	}
	sweets_view_clear_keyboard_focus(compositor);
}

void sweets_close_focus_follow_pointer(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->output == NULL) {
		return;
	}
	struct sweets_compositor *compositor = workspace->output->compositor;
	if (!compositor->config->pointer_follow_focus) {
		return;
	}
	struct sweets_view *focused = sweets_view_focused(compositor);
	if (focused != NULL && focused->workspace == workspace) {
		sweets_cursor_warp_to_view_visible_center(
			compositor->seat, focused);
	}
}
