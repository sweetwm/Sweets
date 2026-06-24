#include "notify/config_error.h"

#include <errno.h>
#include <signal.h>
#include <stdbool.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"

#define SWEETS_NAG_BINARY "sweets-nag"

// Reap the bar child if it already exited (e.g. the user clicked to dismiss)
static void reap_if_dead(struct sweets_compositor *compositor) {
	if (compositor->config_error_nag <= 0) {
		return;
	}
	if (waitpid(compositor->config_error_nag, NULL, WNOHANG) != 0) {
		compositor->config_error_nag = 0;
	}
}

static void kill_nag(struct sweets_compositor *compositor) {
	if (compositor->config_error_nag <= 0) {
		return;
	}
	kill(compositor->config_error_nag, SIGTERM);
	waitpid(compositor->config_error_nag, NULL, 0);
	compositor->config_error_nag = 0;
}

static bool write_all(int fd, const char *data, size_t len) {
	while (len > 0) {
		ssize_t n = write(fd, data, len);
		if (n < 0) {
			if (errno == EINTR) {
				continue;
			}
			return false;
		}
		data += n;
		len -= (size_t)n;
	}
	return true;
}

static void spawn_nag(struct sweets_compositor *compositor, const char *text) {
	int fds[2];
	if (pipe(fds) != 0) {
		wlr_log(WLR_ERROR, "config error bar: pipe failed");
		return;
	}
	pid_t pid = fork();
	if (pid < 0) {
		wlr_log(WLR_ERROR, "config error bar: fork failed");
		close(fds[0]);
		close(fds[1]);
		return;
	}
	if (pid == 0) {
		sigset_t empty;
		sigemptyset(&empty);
		sigprocmask(SIG_SETMASK, &empty, NULL);
		close(fds[1]);
		if (fds[0] != STDIN_FILENO) {
			dup2(fds[0], STDIN_FILENO);
			close(fds[0]);
		}
		execlp(SWEETS_NAG_BINARY, SWEETS_NAG_BINARY, (char *)NULL);
		_exit(127);
	}
	close(fds[0]);
	write_all(fds[1], text, strlen(text));
	close(fds[1]); // EOF tells the bar the message is complete
	compositor->config_error_nag = pid;
}

void sweets_config_error_notify(struct sweets_compositor *compositor) {
	reap_if_dead(compositor);

	const struct sweets_config_error *error = &compositor->config_error;
	if (!error->set || error->message == NULL) {
		kill_nag(compositor);
		return;
	}
	// Replace any existing bar so the latest error is always the one shown
	kill_nag(compositor);
	spawn_nag(compositor, error->message);
}

void sweets_config_error_notify_dismiss(struct sweets_compositor *compositor) {
	kill_nag(compositor);
}

void sweets_config_error_notify_finish(struct sweets_compositor *compositor) {
	kill_nag(compositor);
}
