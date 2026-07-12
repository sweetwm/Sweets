#include "shell/view/close_focus.h"

#include "compositor/compositor.h"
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
	if (view->revealed) {
		// Capture the closing frame with its unfocused border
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
		return;
	}
	sweets_view_clear_keyboard_focus(compositor);
}

void sweets_close_focus_sync_borders(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->output == NULL) {
		return;
	}
	struct sweets_view *focused =
		sweets_view_focused(workspace->output->compositor);
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->revealed) {
			sweets_border_set_focused(view, view == focused);
		}
	}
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
