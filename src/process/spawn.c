#define _GNU_SOURCE // NOLINT(bugprone-reserved-identifier)

#include "process/spawn.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "process/supervisor_internal.h"

static void report_child_error(int fd, int child_errno) {
	const char *data = (const char *)&child_errno;
	size_t remaining = sizeof(child_errno);
	while (remaining > 0) {
		ssize_t written = write(fd, data, remaining);
		if (written < 0) {
			if (errno == EINTR) {
				continue;
			}
			break;
		}
		data += written;
		remaining -= (size_t)written;
	}
	_exit(127);
}

static void reset_child_signals(int error_fd) {
	sigset_t empty;
	if (sigemptyset(&empty) < 0 ||
		sigprocmask(SIG_SETMASK, &empty, NULL) < 0 ||
		signal(SIGPIPE, SIG_DFL) == SIG_ERR) {
		report_child_error(error_fd, errno);
	}
}

static void prepare_stdin(int stdin_fd, int error_fd) {
	if (stdin_fd < 0) {
		return;
	}
	int flags = fcntl(stdin_fd, F_GETFL, 0);
	if (flags < 0 || fcntl(stdin_fd, F_SETFL, flags & ~O_NONBLOCK) < 0) {
		report_child_error(error_fd, errno);
	}
	if (stdin_fd != STDIN_FILENO) {
		if (dup2(stdin_fd, STDIN_FILENO) < 0) {
			report_child_error(error_fd, errno);
		}
		close(stdin_fd);
		return;
	}
	int fd_flags = fcntl(STDIN_FILENO, F_GETFD, 0);
	if (fd_flags < 0 ||
		fcntl(STDIN_FILENO, F_SETFD, fd_flags & ~FD_CLOEXEC) < 0) {
		report_child_error(error_fd, errno);
	}
}

static void exec_child(const char *const argv[], int stdin_fd, int error_fd) {
	reset_child_signals(error_fd);
	if (setsid() < 0) {
		report_child_error(error_fd, errno);
	}
	prepare_stdin(stdin_fd, error_fd);
	execvp(argv[0], (char *const *)argv);
	report_child_error(error_fd, errno);
}

struct sweets_process_child *sweets_process_spawn_argv(
	struct sweets_process_supervisor *supervisor, const char *const argv[],
	const struct sweets_spawn_options *options) {
	if (supervisor == NULL || argv == NULL || argv[0] == NULL) {
		return NULL;
	}
	const struct sweets_spawn_options defaults = {.stdin_fd = -1};
	if (options == NULL) {
		options = &defaults;
	}

	int error_pipe[2];
	if (pipe2(error_pipe, O_CLOEXEC | O_NONBLOCK) < 0) {
		wlr_log(WLR_ERROR, "failed to create exec status pipe: %s",
			strerror(errno));
		return NULL;
	}
	struct sweets_process_child *child = sweets_process_child_prepare(
		supervisor, argv[0], options->terminate_on_shutdown,
		options->on_exit, options->data);
	if (child == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate child state for %s",
			argv[0]);
		close(error_pipe[0]);
		close(error_pipe[1]);
		return NULL;
	}

	pid_t pid = fork();
	if (pid < 0) {
		wlr_log(WLR_ERROR, "fork failed for %s: %s", argv[0],
			strerror(errno));
		sweets_process_child_cancel(child);
		close(error_pipe[0]);
		close(error_pipe[1]);
		return NULL;
	}
	if (pid == 0) {
		close(error_pipe[0]);
		exec_child(argv, options->stdin_fd, error_pipe[1]);
	}

	close(error_pipe[1]);
	sweets_process_child_started(child, pid, error_pipe[0]);
	return child;
}

bool sweets_spawn_detached_argv(struct sweets_process_supervisor *supervisor,
	const char *const argv[]) {
	const struct sweets_spawn_options options = {.stdin_fd = -1};
	return sweets_process_spawn_argv(supervisor, argv, &options) != NULL;
}

static bool spawn_shell(struct sweets_process_supervisor *supervisor,
	const char *cmd, bool terminate_on_shutdown) {
	if (cmd == NULL) {
		return false;
	}
	const char *argv[] = {"/bin/sh", "-c", cmd, NULL};
	const struct sweets_spawn_options options = {
		.stdin_fd = -1,
		.terminate_on_shutdown = terminate_on_shutdown,
	};
	return sweets_process_spawn_argv(supervisor, argv, &options) != NULL;
}

bool sweets_spawn_detached(
	struct sweets_process_supervisor *supervisor, const char *cmd) {
	return spawn_shell(supervisor, cmd, false);
}

bool sweets_spawn_supervised(
	struct sweets_process_supervisor *supervisor, const char *cmd) {
	return spawn_shell(supervisor, cmd, true);
}
