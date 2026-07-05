#include <stddef.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/reload.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "layout/layout.h"
#include "layout/placement/floating.h"
#include "layout/resize/keyboard.h"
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

// Modifiers that matter for matching; lock keys (Caps/Num) are ignored
#define SWEETS_BINDING_MODS                                                    \
	(WLR_MODIFIER_SHIFT | WLR_MODIFIER_CTRL | WLR_MODIFIER_ALT |           \
		WLR_MODIFIER_LOGO)
#define SWEETS_KEY_SEQUENCE_TIMEOUT_MS 1000

static int handle_key_sequence_timeout(void *data) {
	struct sweets_seat *seat = data;
	seat->key_sequence.length = 0;
	return 0;
}

bool sweets_keybindings_init(struct sweets_seat *seat) {
	seat->key_sequence.timer =
		wl_event_loop_add_timer(seat->compositor->event_loop,
			handle_key_sequence_timeout, seat);
	if (seat->key_sequence.timer == NULL) {
		wlr_log(WLR_ERROR, "failed to create key sequence timer");
		return false;
	}
	return true;
}

void sweets_keybindings_finish(struct sweets_seat *seat) {
	if (seat->key_sequence.timer != NULL) {
		wl_event_source_remove(seat->key_sequence.timer);
		seat->key_sequence.timer = NULL;
	}
	seat->key_sequence.length = 0;
}

void sweets_keybindings_reset(struct sweets_compositor *compositor) {
	if (compositor == NULL || compositor->seat == NULL) {
		return;
	}
	struct sweets_seat *seat = compositor->seat;
	seat->key_sequence.length = 0;
	if (seat->key_sequence.timer != NULL) {
		wl_event_source_timer_update(seat->key_sequence.timer, 0);
	}
}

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

static void run_action(struct sweets_compositor *compositor,
	const struct sweets_keybinding *binding) {
	switch (binding->action) {
	case SWEETS_ACTION_SPAWN:
		sweets_spawn_detached(binding->spawn_command);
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
	case SWEETS_ACTION_TOGGLE_FLOATING: {
		struct sweets_view *view = sweets_view_focused(compositor);
		if (view != NULL) {
			sweets_view_toggle_floating(view);
		}
		break;
	}
	case SWEETS_ACTION_TOGGLE_FULLSCREEN:
		sweets_view_toggle_fullscreen(sweets_view_focused(compositor));
		break;
	case SWEETS_ACTION_TOGGLE_MAXIMIZE:
		sweets_view_toggle_maximize(sweets_view_focused(compositor));
		break;
	case SWEETS_ACTION_MINIMIZE:
		sweets_view_set_minimized(
			sweets_view_focused(compositor), true);
		break;
	case SWEETS_ACTION_UNMINIMIZE:
		sweets_view_restore_last_minimized(compositor);
		break;
	case SWEETS_ACTION_WORKSPACE_SWITCH:
		sweets_workspace_switch(compositor,
			sweets_output_current(compositor), binding->arg);
		break;
	case SWEETS_ACTION_WORKSPACE_MOVE:
		sweets_workspace_move_view(compositor,
			sweets_view_focused(compositor), binding->arg);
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
	case SWEETS_ACTION_LAYOUT_SET:
		sweets_layout_set_kind(
			compositor, (enum sweets_layout_kind)binding->arg);
		break;
	case SWEETS_ACTION_LAYOUT_CYCLE:
		sweets_layout_cycle_kind(compositor, binding->arg);
		break;
	case SWEETS_ACTION_MASTER_POSITION_SET:
		sweets_layout_set_master_position(
			compositor, (enum sweets_master_position)binding->arg);
		break;
	case SWEETS_ACTION_MASTER_POSITION_CYCLE:
		sweets_layout_cycle_master_position(compositor);
		break;
	case SWEETS_ACTION_GRID_BALANCE:
		sweets_layout_grid_balance(compositor);
		break;
	case SWEETS_ACTION_NONE:
		break;
	}
}

static bool sequence_prefix_matches(const struct sweets_keybinding *binding,
	const struct sweets_seat *seat) {
	if (binding->sequence_length <= seat->key_sequence.length) {
		return false;
	}
	for (size_t i = 0; i < seat->key_sequence.length; i++) {
		const struct sweets_key_combo *combo = &binding->sequence[i];
		if (combo->modifiers != seat->key_sequence.modifiers[i] ||
			combo->keysym != seat->key_sequence.keysyms[i]) {
			return false;
		}
	}
	return true;
}

bool sweets_keybinding_dispatch(struct sweets_compositor *compositor,
	xkb_keysym_t sym, uint32_t modifiers) {
	uint32_t mods = modifiers & SWEETS_BINDING_MODS;
	struct sweets_config *config = compositor->config;
	struct sweets_seat *seat = compositor->seat;
	bool waiting = false;
	for (size_t i = 0; i < config->binding_count; i++) {
		struct sweets_keybinding *binding = &config->bindings[i];
		if (!sequence_prefix_matches(binding, seat)) {
			continue;
		}
		const struct sweets_key_combo *combo =
			&binding->sequence[seat->key_sequence.length];
		if (combo->keysym != sym || combo->modifiers != mods) {
			continue;
		}
		if (binding->sequence_length == seat->key_sequence.length + 1) {
			run_action(compositor, binding);
			sweets_keybindings_reset(compositor);
			return true;
		}
		waiting = true;
	}
	if (waiting) {
		if (seat->key_sequence.length ==
			SWEETS_MAX_KEY_SEQUENCE_STEPS) {
			sweets_keybindings_reset(compositor);
			return true;
		}
		size_t step = seat->key_sequence.length++;
		seat->key_sequence.modifiers[step] = mods;
		seat->key_sequence.keysyms[step] = sym;
		wl_event_source_timer_update(seat->key_sequence.timer,
			SWEETS_KEY_SEQUENCE_TIMEOUT_MS);
		return true;
	}
	if (seat->key_sequence.length != 0) {
		sweets_keybindings_reset(compositor);
		return true;
	}
	return false;
}
