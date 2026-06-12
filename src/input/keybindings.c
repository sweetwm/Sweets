#include <sys/wait.h>
#include <unistd.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon-keysyms.h>

#include "sweets/keybindings.h"
#include "sweets/layout.h"
#include "sweets/server.h"
#include "sweets/view.h"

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

bool sweets_keybinding_handle(struct sweets_server *server, xkb_keysym_t sym) {
	switch (sym) {
	case XKB_KEY_Return:
		spawn(SWEETS_DEFAULT_TERMINAL);
		return true;
	case XKB_KEY_q:
		sweets_view_close(sweets_view_focused(server));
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
	case XKB_KEY_Q:
		// Super+Shift+Q quits the compositor.
		wl_display_terminate(server->wl_display);
		return true;
	default:
		return false;
	}
}
