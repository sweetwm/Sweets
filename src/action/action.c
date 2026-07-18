#include "action/action.h"

#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/reload.h"
#include "input/input.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/placement/floating.h"
#include "layout/resize/handlers.h"
#include "notify/config_error.h"
#include "output/output.h"
#include "process/spawn.h"
#include "shell/navigation/focus.h"
#include "shell/navigation/move.h"
#include "shell/view/display_mode.h"
#include "shell/view/minimize.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static void focus_and_follow(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	if (view == NULL || !compositor->config->pointer_follow_focus) {
		return;
	}
	// Restore the pointer to where it last sat on this view, else center
	if (compositor->config->pointer_follow_focus_restore &&
		view->cursor_saved) {
		sweets_cursor_warp_to_view_offset(compositor->seat, view,
			view->cursor_dx, view->cursor_dy);
	} else {
		sweets_cursor_warp_to_view_center(compositor->seat, view);
	}
}

struct pointer_grip {
	struct sweets_view *view;
	double fx, fy;
	bool held;
};

static struct pointer_grip pointer_grip_capture(
	struct sweets_compositor *compositor) {
	struct pointer_grip grip = {.view = sweets_view_focused(compositor)};
	if (!compositor->config->pointer_follow_focus) {
		return grip;
	}
	grip.held = sweets_cursor_view_fraction(
		compositor->seat, grip.view, &grip.fx, &grip.fy);
	return grip;
}

static void pointer_grip_follow(
	struct sweets_compositor *compositor, struct pointer_grip grip) {
	if (grip.view == NULL || !compositor->config->pointer_follow_focus) {
		return;
	}
	if (grip.held) {
		sweets_cursor_warp_to_view_fraction(
			compositor->seat, grip.view, grip.fx, grip.fy);
	} else {
		focus_and_follow(compositor, grip.view);
	}
}

void sweets_action_run(struct sweets_compositor *compositor,
	enum sweets_action action, int arg, const char *spawn_command) {
	switch (action) {
	case SWEETS_ACTION_SPAWN:
		sweets_spawn_detached(compositor->processes, spawn_command);
		break;
	case SWEETS_ACTION_CLOSE:
		sweets_view_close(sweets_view_focused(compositor));
		break;
	case SWEETS_ACTION_QUIT:
		wl_display_terminate(compositor->wl_display);
		break;
	case SWEETS_ACTION_RELOAD:
		sweets_config_reload(compositor);
		break;
	case SWEETS_ACTION_DISMISS_ERROR:
		sweets_config_error_notify_dismiss(compositor);
		break;
	case SWEETS_ACTION_FOCUS_NEXT:
		focus_and_follow(
			compositor, sweets_view_cycle_focus(compositor, +1));
		break;
	case SWEETS_ACTION_FOCUS_PREV:
		focus_and_follow(
			compositor, sweets_view_cycle_focus(compositor, -1));
		break;
	case SWEETS_ACTION_FOCUS_LEFT:
		focus_and_follow(compositor,
			sweets_view_focus_direction(compositor, -1, 0));
		break;
	case SWEETS_ACTION_FOCUS_RIGHT:
		focus_and_follow(compositor,
			sweets_view_focus_direction(compositor, +1, 0));
		break;
	case SWEETS_ACTION_FOCUS_UP:
		focus_and_follow(compositor,
			sweets_view_focus_direction(compositor, 0, -1));
		break;
	case SWEETS_ACTION_FOCUS_DOWN:
		focus_and_follow(compositor,
			sweets_view_focus_direction(compositor, 0, +1));
		break;
	case SWEETS_ACTION_MOVE_LEFT:
		focus_and_follow(compositor,
			sweets_view_move_direction(compositor, -1, 0));
		break;
	case SWEETS_ACTION_MOVE_RIGHT:
		focus_and_follow(compositor,
			sweets_view_move_direction(compositor, +1, 0));
		break;
	case SWEETS_ACTION_MOVE_UP:
		focus_and_follow(compositor,
			sweets_view_move_direction(compositor, 0, -1));
		break;
	case SWEETS_ACTION_MOVE_DOWN:
		focus_and_follow(compositor,
			sweets_view_move_direction(compositor, 0, +1));
		break;
	case SWEETS_ACTION_MOVE_EJECT_LEFT:
		focus_and_follow(compositor,
			sweets_view_eject_move_direction(compositor, -1, 0));
		break;
	case SWEETS_ACTION_MOVE_EJECT_RIGHT:
		focus_and_follow(compositor,
			sweets_view_eject_move_direction(compositor, +1, 0));
		break;
	case SWEETS_ACTION_MOVE_EJECT_UP:
		focus_and_follow(compositor,
			sweets_view_eject_move_direction(compositor, 0, -1));
		break;
	case SWEETS_ACTION_MOVE_EJECT_DOWN:
		focus_and_follow(compositor,
			sweets_view_eject_move_direction(compositor, 0, +1));
		break;
	case SWEETS_ACTION_TOGGLE_FLOATING: {
		struct sweets_view *view = sweets_view_focused(compositor);
		if (view != NULL) {
			struct pointer_grip grip =
				pointer_grip_capture(compositor);
			sweets_view_toggle_floating(view);
			pointer_grip_follow(compositor, grip);
		}
		break;
	}
	case SWEETS_ACTION_TOGGLE_FULLSCREEN: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_view_toggle_fullscreen(sweets_view_focused(compositor));
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_TOGGLE_MAXIMIZE: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_view_toggle_maximize(sweets_view_focused(compositor));
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_MINIMIZE:
		// Focus moves to a neighbor, so follow the new focus, not the
		// window being hidden
		sweets_view_set_minimized(
			sweets_view_focused(compositor), true);
		focus_and_follow(compositor, sweets_view_focused(compositor));
		break;
	case SWEETS_ACTION_UNMINIMIZE:
		if (sweets_view_restore_last_minimized(compositor)) {
			focus_and_follow(
				compositor, sweets_view_focused(compositor));
		}
		break;
	case SWEETS_ACTION_WORKSPACE_SWITCH:
		sweets_workspace_switch(
			compositor, sweets_output_current(compositor), arg);
		break;
	case SWEETS_ACTION_WORKSPACE_MOVE:
		sweets_workspace_move_view(
			compositor, sweets_view_focused(compositor), arg);
		break;
	case SWEETS_ACTION_SPECIAL_TOGGLE:
		sweets_special_workspace_toggle(compositor);
		break;
	case SWEETS_ACTION_SPECIAL_MOVE:
		sweets_special_workspace_move_focused(compositor);
		break;
	case SWEETS_ACTION_RESIZE_GROW:
		sweets_layout_resize_focused(compositor, false, true);
		break;
	case SWEETS_ACTION_RESIZE_SHRINK:
		sweets_layout_resize_focused(compositor, false, false);
		break;
	case SWEETS_ACTION_RESIZE_GROW_VERTICAL:
		sweets_layout_resize_focused(compositor, true, true);
		break;
	case SWEETS_ACTION_RESIZE_SHRINK_VERTICAL:
		sweets_layout_resize_focused(compositor, true, false);
		break;
	case SWEETS_ACTION_LAYOUT_SET: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_layout_set_kind(
			compositor, (enum sweets_layout_kind)arg);
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_LAYOUT_CYCLE: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_layout_cycle_kind(compositor, arg);
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_MASTER_POSITION_SET: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_layout_set_master_position(
			compositor, (enum sweets_master_position)arg);
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_MASTER_POSITION_CYCLE: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_layout_cycle_master_position(compositor);
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_GRID_BALANCE: {
		struct pointer_grip grip = pointer_grip_capture(compositor);
		sweets_layout_grid_balance(compositor);
		pointer_grip_follow(compositor, grip);
		break;
	}
	case SWEETS_ACTION_GROUP_TOGGLE:
		sweets_group_toggle_focused(compositor);
		break;
	case SWEETS_ACTION_TAB_CYCLE:
		sweets_group_cycle_tab(compositor, arg);
		break;
	case SWEETS_ACTION_TAB_MOVE:
		sweets_group_move_tab(compositor, arg);
		break;
	case SWEETS_ACTION_TAB_EJECT:
		sweets_group_eject_focused(compositor);
		break;
	case SWEETS_ACTION_NONE:
		break;
	}
}
