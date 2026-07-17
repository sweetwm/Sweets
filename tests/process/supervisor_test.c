#define _GNU_SOURCE // NOLINT(bugprone-reserved-identifier)

#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <wayland-server-core.h>

#include "notify/message.h"
#include "process/pipe_writer.h"
#include "process/spawn.h"
#include "process/supervisor.h"

struct exit_state {
	bool done;
	int status;
};

static void handle_exit(void *data, int status) {
	struct exit_state *state = data;
	state->done = true;
	state->status = status;
}

static void dispatch_until(struct wl_event_loop *event_loop, const bool *done) {
	for (int attempt = 0; attempt < 100 && !*done; attempt++) {
		assert(wl_event_loop_dispatch(event_loop, 20) >= 0);
	}
	assert(*done);
}

static void test_message_limit(void) {
	size_t len = 0;
	bool truncated = true;
	char *short_copy = sweets_config_error_display_copy(
		"short error", &len, &truncated);
	assert(short_copy != NULL);
	assert(strcmp(short_copy, "short error") == 0);
	assert(len == strlen("short error"));
	assert(!truncated);
	free(short_copy);

	const char suffix[] = "\n[config error truncated]\n";
	size_t prefix = SWEETS_CONFIG_ERROR_DISPLAY_MAX - strlen(suffix);
	char *long_message = malloc(SWEETS_CONFIG_ERROR_DISPLAY_MAX + 2);
	assert(long_message != NULL);
	memset(long_message, 'a', SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1);
	long_message[SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1] = '\0';
	long_message[prefix - 1] = (char)0xE2;
	long_message[prefix] = (char)0x82;
	long_message[prefix + 1] = (char)0xAC;

	char *long_copy = sweets_config_error_display_copy(
		long_message, &len, &truncated);
	assert(long_copy != NULL);
	assert(truncated);
	assert(len <= SWEETS_CONFIG_ERROR_DISPLAY_MAX);
	assert(strcmp(long_copy + len - strlen(suffix), suffix) == 0);
	assert((unsigned char)long_copy[len - strlen(suffix) - 1] == 'a');
	free(long_copy);
	free(long_message);
}

static void test_nonblocking_writer(struct wl_event_loop *event_loop) {
	int pipe_fds[2];
	assert(pipe2(pipe_fds, O_CLOEXEC | O_NONBLOCK) == 0);
	char fill[4096] = {0};
	size_t filled = 0;
	for (;;) {
		ssize_t written = write(pipe_fds[1], fill, sizeof(fill));
		if (written > 0) {
			filled += (size_t)written;
			continue;
		}
		assert(written < 0);
		assert(errno == EAGAIN || errno == EWOULDBLOCK);
		break;
	}

	const char payload[] = "event-loop payload";
	char *owned = strdup(payload);
	assert(owned != NULL);
	struct sweets_pipe_writer *writer = sweets_pipe_writer_create(
		event_loop, pipe_fds[1], owned, strlen(owned));
	assert(writer != NULL);
	assert(wl_event_loop_dispatch(event_loop, 0) >= 0);
	assert(sweets_pipe_writer_active(writer));

	size_t drained = 0;
	while (drained < filled) {
		ssize_t count = read(pipe_fds[0], fill, sizeof(fill));
		assert(count > 0);
		drained += (size_t)count;
	}
	for (int attempt = 0; attempt < 20 && sweets_pipe_writer_active(writer);
		attempt++) {
		assert(wl_event_loop_dispatch(event_loop, 20) >= 0);
	}
	assert(!sweets_pipe_writer_active(writer));

	char result[sizeof(payload)] = {0};
	size_t offset = 0;
	while (offset < strlen(payload)) {
		ssize_t count = read(
			pipe_fds[0], result + offset, sizeof(result) - offset);
		assert(count > 0);
		offset += (size_t)count;
	}
	assert(strcmp(result, payload) == 0);
	close(pipe_fds[0]);
	sweets_pipe_writer_destroy(writer);
}

static void test_tracked_reaping(struct wl_event_loop *event_loop,
	struct sweets_process_supervisor *supervisor) {
	pid_t untracked = fork();
	assert(untracked >= 0);
	if (untracked == 0) {
		execl("/bin/sh", "sh", "-c", "exit 42", (void *)NULL);
		_exit(127);
	}

	struct exit_state state = {0};
	const char *argv[] = {"/bin/sh", "-c", "exit 23", NULL};
	const struct sweets_spawn_options options = {
		.stdin_fd = -1,
		.on_exit = handle_exit,
		.data = &state,
	};
	assert(sweets_process_spawn_argv(supervisor, argv, &options) != NULL);
	dispatch_until(event_loop, &state.done);
	assert(WIFEXITED(state.status));
	assert(WEXITSTATUS(state.status) == 23);

	int status = 0;
	pid_t result;
	do {
		result = waitpid(untracked, &status, 0);
	} while (result < 0 && errno == EINTR);
	assert(result == untracked);
	assert(WIFEXITED(status));
	assert(WEXITSTATUS(status) == 42);
}

static void test_exec_failure(struct wl_event_loop *event_loop,
	struct sweets_process_supervisor *supervisor) {
	struct exit_state state = {0};
	const char *argv[] = {"/definitely/missing/sweets-test", NULL};
	const struct sweets_spawn_options options = {
		.stdin_fd = -1,
		.on_exit = handle_exit,
		.data = &state,
	};
	assert(sweets_process_spawn_argv(supervisor, argv, &options) != NULL);
	dispatch_until(event_loop, &state.done);
	assert(WIFEXITED(state.status));
	assert(WEXITSTATUS(state.status) != 0);
}

static void wait_for_file(struct wl_event_loop *event_loop, const char *path) {
	for (int attempt = 0; attempt < 100 && access(path, F_OK) < 0;
		attempt++) {
		assert(wl_event_loop_dispatch(event_loop, 20) >= 0);
	}
	assert(access(path, F_OK) == 0);
}

static struct sweets_process_child *spawn_stubborn(
	struct sweets_process_supervisor *supervisor, const char *ready_path,
	bool terminate_on_shutdown, struct exit_state *state) {
	char command[PATH_MAX + 80];
	assert(snprintf(command, sizeof(command),
		       "trap '' TERM; : > '%s'; while :; do sleep 1; done",
		       ready_path) < (int)sizeof(command));
	const char *argv[] = {"/bin/sh", "-c", command, NULL};
	const struct sweets_spawn_options options = {
		.stdin_fd = -1,
		.terminate_on_shutdown = terminate_on_shutdown,
		.on_exit = handle_exit,
		.data = state,
	};
	return sweets_process_spawn_argv(supervisor, argv, &options);
}

static void test_bounded_termination(struct wl_event_loop *event_loop,
	struct sweets_process_supervisor *supervisor) {
	char ready[] = "/tmp/sweets-child-ready-XXXXXX";
	int ready_fd = mkstemp(ready);
	assert(ready_fd >= 0);
	close(ready_fd);
	assert(unlink(ready) == 0);

	struct exit_state state = {0};
	struct sweets_process_child *child =
		spawn_stubborn(supervisor, ready, false, &state);
	assert(child != NULL);
	wait_for_file(event_loop, ready);
	sweets_process_child_terminate(child, 30);
	dispatch_until(event_loop, &state.done);
	assert(WIFSIGNALED(state.status));
	assert(WTERMSIG(state.status) == SIGKILL);
	assert(unlink(ready) == 0);
}

static void test_shutdown_cleanup(struct wl_event_loop *event_loop,
	struct sweets_process_supervisor *supervisor) {
	char ready[] = "/tmp/sweets-shutdown-ready-XXXXXX";
	int ready_fd = mkstemp(ready);
	assert(ready_fd >= 0);
	close(ready_fd);
	assert(unlink(ready) == 0);

	struct exit_state state = {0};
	struct sweets_process_child *child =
		spawn_stubborn(supervisor, ready, true, &state);
	assert(child != NULL);
	pid_t pid = sweets_process_child_pid(child);
	wait_for_file(event_loop, ready);

	struct timespec before;
	struct timespec after;
	assert(clock_gettime(CLOCK_MONOTONIC, &before) == 0);
	sweets_process_supervisor_destroy(supervisor);
	assert(clock_gettime(CLOCK_MONOTONIC, &after) == 0);
	int64_t elapsed_ms =
		(int64_t)(after.tv_sec - before.tv_sec) * 1000 +
		(int64_t)(after.tv_nsec - before.tv_nsec) / 1000000;
	assert(elapsed_ms < 1000);
	assert(state.done);

	int status = 0;
	pid_t result = waitpid(pid, &status, WNOHANG);
	assert(result == pid || (result < 0 && errno == ECHILD));
	assert(unlink(ready) == 0);
}

int main(void) {
	signal(SIGPIPE, SIG_IGN);
	test_message_limit();

	struct wl_display *display = wl_display_create();
	assert(display != NULL);
	struct wl_event_loop *event_loop = wl_display_get_event_loop(display);
	assert(event_loop != NULL);
	struct sweets_process_supervisor *supervisor =
		sweets_process_supervisor_create(event_loop);
	assert(supervisor != NULL);

	test_nonblocking_writer(event_loop);
	test_tracked_reaping(event_loop, supervisor);
	test_exec_failure(event_loop, supervisor);
	test_bounded_termination(event_loop, supervisor);
	test_shutdown_cleanup(event_loop, supervisor);
	wl_display_destroy(display);
	return 0;
}
