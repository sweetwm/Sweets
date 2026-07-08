#include "process/spawn.h"

#include <signal.h>
#include <sys/wait.h>
#include <unistd.h>
#include <wlr/util/log.h>

static void reset_child_signal_mask(void) {
	sigset_t empty;
	sigemptyset(&empty);
	sigprocmask(SIG_SETMASK, &empty, NULL);
}

void sweets_spawn_detached_argv(const char *const argv[]) {
	if (argv == NULL || argv[0] == NULL) {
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
			reset_child_signal_mask();
			execvp(argv[0], (char *const *)argv);
			_exit(127);
		}
		_exit(0);
	}
	waitpid(pid, NULL, 0);
}

void sweets_spawn_detached(const char *cmd) {
	if (cmd == NULL) {
		return;
	}
	const char *argv[] = {"/bin/sh", "-c", cmd, NULL};
	sweets_spawn_detached_argv(argv);
}

// Run cmd via /bin/sh -c and wait for it
void sweets_spawn_sync(const char *cmd) {
	if (cmd == NULL) {
		return;
	}
	pid_t pid = fork();
	if (pid < 0) {
		wlr_log(WLR_ERROR, "fork failed for sync spawn");
		return;
	}
	if (pid == 0) {
		reset_child_signal_mask();
		execl("/bin/sh", "/bin/sh", "-c", cmd, (void *)NULL);
		_exit(127);
	}
	waitpid(pid, NULL, 0);
}
