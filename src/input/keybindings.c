#include <sys/wait.h>
#include <unistd.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon-keysyms.h>

#include "sweets/keybindings.h"
#include "sweets/layout.h"
#include "sweets/server.h"
#include "sweets/view.h"
#include "sweets/workspace.h"

#define SWEETS_DEFAULT_TERMINAL "foot"

// Spawn a command detached from the compositor
static void spawn(const char *cmd) {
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

bool sweets_keybinding_handle(
	struct sweets_server *server, xkb_keysym_t sym, uint32_t modifiers) {
	bool shift = modifiers & WLR_MODIFIER_SHIFT;

	// Super+[1-9] switches workspace; Super+Shift+[1-9] moves the focused
	// view to that workspace on its own output
	if (sym >= XKB_KEY_1 && sym <= XKB_KEY_9) {
		int index = sym - XKB_KEY_1;
		if (shift) {
			sweets_workspace_move_view(
				server, sweets_view_focused(server), index);
		} else {
			sweets_workspace_switch(
				server, sweets_output_current(server), index);
		}
		return true;
	}

	switch (sym) {
	case XKB_KEY_Return:
		spawn(SWEETS_DEFAULT_TERMINAL);
		return true;
	case XKB_KEY_q:
		// Super+Shift+Q quits the compositor; Super+Q closes the
		// window
		if (shift) {
			wl_display_terminate(server->wl_display);
		} else {
			sweets_view_close(sweets_view_focused(server));
		}
		return true;
	case XKB_KEY_j:
		sweets_view_cycle_focus(server, +1);
		return true;
	case XKB_KEY_k:
		sweets_view_cycle_focus(server, -1);
		return true;
	case XKB_KEY_space: {
		struct sweets_view *view = sweets_view_focused(server);
		if (view != NULL) {
			sweets_view_toggle_floating(view);
		}
		return true;
	}
	default:
		return false;
	}
}
