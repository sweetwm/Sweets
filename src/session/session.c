#include "session/session.h"

#include <stdbool.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "compositor.h"

#define SWEETS_SESSION_ENV_VARS                                                \
	"WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE"

static void run_detached(const char *cmd) {
	pid_t pid = fork();
	if (pid < 0) {
		wlr_log(WLR_ERROR, "fork failed for session command");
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

static bool session_managed(void) {
	const char *flag = getenv("SWEETS_SESSION");
	return flag != NULL && flag[0] == '1' && flag[1] == '\0';
}

void sweets_session_start(struct sweets_compositor *compositor) {
	if (!session_managed()) {
		return;
	}

	run_detached("command -v dbus-update-activation-environment >/dev/null "
		     "2>&1 && "
		     "dbus-update-activation-environment "
		     "--systemd " SWEETS_SESSION_ENV_VARS
		     "; command -v systemctl >/dev/null 2>&1 && "
		     "systemctl --user start --no-block sweets-session.target");
	wlr_log(WLR_INFO,
		"session integration: synced activation env, started "
		"sweets-session.target (WAYLAND_DISPLAY=%s)",
		compositor->socket);
}

void sweets_session_stop(struct sweets_compositor *compositor) {
	(void)compositor;
	if (!session_managed()) {
		return;
	}
	run_detached("command -v systemctl >/dev/null 2>&1 && "
		     "systemctl --user stop --no-block sweets-session.target");
}
