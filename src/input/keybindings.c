#include <stddef.h>
#include <sys/wait.h>
#include <unistd.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/util/log.h>

#include "compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/keybindings.h"
#include "layout/layout.h"
#include "output.h"
#include "shell/display_mode.h"
#include "shell/focus.h"
#include "shell/move.h"
#include "shell/view.h"
#include "workspace/workspace.h"

// Modifiers that matter for matching; lock keys (Caps/Num) are ignored
#define SWEETS_BINDING_MODS                                                    \
	(WLR_MODIFIER_SHIFT | WLR_MODIFIER_CTRL | WLR_MODIFIER_ALT |           \
		WLR_MODIFIER_LOGO)

// Spawn detached without leaving a zombie
static void spawn(const char *cmd) {
	if (cmd == NULL) {
		return;
	}
	pid_t pid = fork();
	if (pid < 0) {
		wlr_log(WLR_ERROR, "fork failed for spawn");
		return;
	}
	if (pid == 0) {
		setsid();
		if (fork() == 0) {
			execl("/bin/sh", "/bin/sh", "-c", cmd, (void *)NULL);
			_exit(127);
		}
		_exit(0);
	}
	waitpid(pid, NULL, 0);
}

static void reload_config(struct sweets_compositor *compositor) {
	struct sweets_config *fresh = sweets_config_load(NULL);
	if (fresh == NULL) {
		wlr_log(WLR_ERROR, "config reload failed; keeping current");
		return;
	}
	if (!sweets_config_apply_env(fresh)) {
		wlr_log(WLR_ERROR, "config env apply failed; keeping current");
		sweets_config_destroy(fresh);
		return;
	}
	sweets_config_destroy(compositor->config);
	compositor->config = fresh;
	sweets_output_apply_config(compositor);
	sweets_workspace_apply_config(compositor);
	sweets_keyboard_apply_config(compositor);
	sweets_cursor_apply_config(compositor);
	wlr_log(WLR_INFO, "config reloaded");
}

static void focus_and_follow(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	if (compositor->config->pointer_follow_focus) {
		sweets_cursor_warp_to_view_center(compositor->seat, view);
	}
}

static void run_action(struct sweets_compositor *compositor,
	const struct sweets_keybinding *binding) {
	switch (binding->action) {
	case SWEETS_ACTION_SPAWN:
		spawn(binding->spawn_command);
		break;
	case SWEETS_ACTION_CLOSE:
		sweets_view_close(sweets_view_focused(compositor));
		break;
	case SWEETS_ACTION_QUIT:
		wl_display_terminate(compositor->wl_display);
		break;
	case SWEETS_ACTION_RELOAD:
		reload_config(compositor);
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
	case SWEETS_ACTION_WORKSPACE_SWITCH:
		sweets_workspace_switch(compositor,
			sweets_output_current(compositor), binding->arg);
		break;
	case SWEETS_ACTION_WORKSPACE_MOVE:
		sweets_workspace_move_view(compositor,
			sweets_view_focused(compositor), binding->arg);
		break;
	case SWEETS_ACTION_NONE:
		break;
	}
}

bool sweets_keybinding_dispatch(struct sweets_compositor *compositor,
	xkb_keysym_t sym, uint32_t modifiers) {
	uint32_t mods = modifiers & SWEETS_BINDING_MODS;
	struct sweets_config *config = compositor->config;
	for (size_t i = 0; i < config->binding_count; i++) {
		struct sweets_keybinding *binding = &config->bindings[i];
		if (binding->keysym == sym && binding->modifiers == mods) {
			run_action(compositor, binding);
			return true;
		}
	}
	return false;
}
