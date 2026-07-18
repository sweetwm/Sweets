#define _GNU_SOURCE // NOLINT(bugprone-reserved-identifier)

#include "notify/config_error.h"

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "notify/message.h"
#include "process/pipe_writer.h"
#include "process/spawn.h"

#define SWEETS_NAG_TERM_GRACE_MS 500

struct sweets_config_error_nag {
	struct sweets_compositor *compositor;
	struct sweets_process_child *child;
	struct sweets_pipe_writer *writer;
};

static bool executable_file(const char *path) {
	struct stat stat_buffer;
	return stat(path, &stat_buffer) == 0 && S_ISREG(stat_buffer.st_mode) &&
	       access(path, X_OK) == 0;
}

static bool nag_sibling_path(char path[PATH_MAX]) {
	ssize_t len = readlink("/proc/self/exe", path, PATH_MAX - 1);
	if (len <= 0 || len >= PATH_MAX) {
		return false;
	}
	path[len] = '\0';
	char *slash = strrchr(path, '/');
	if (slash == NULL) {
		return false;
	}
	size_t directory_len = (size_t)(slash - path + 1);
	const char binary[] = "sweetnag";
	if (directory_len + sizeof(binary) > PATH_MAX) {
		return false;
	}
	memcpy(path + directory_len, binary, sizeof(binary));
	return executable_file(path);
}

static bool nag_resolve_path(char path[PATH_MAX]) {
	if (nag_sibling_path(path)) {
		return true;
	}
	int written = snprintf(path, PATH_MAX, "%s", SWEETS_NAG_PATH);
	return written > 0 && written < PATH_MAX && executable_file(path);
}

static void color_hex(char buf[10], const float color[4]) {
	int red = (int)(color[0] * 255.0f + 0.5f);
	int green = (int)(color[1] * 255.0f + 0.5f);
	int blue = (int)(color[2] * 255.0f + 0.5f);
	int alpha = (int)(color[3] * 255.0f + 0.5f);
	if (alpha >= 255) {
		snprintf(buf, 10, "#%02X%02X%02X", red, green, blue);
	} else {
		snprintf(buf, 10, "#%02X%02X%02X%02X", red, green, blue, alpha);
	}
}

static void nag_handle_exit(void *data, int status) {
	struct sweets_config_error_nag *nag = data;
	if (nag->compositor->config_error_nag == nag) {
		nag->compositor->config_error_nag = NULL;
	}
	sweets_pipe_writer_destroy(nag->writer);
	free(nag);
}

static void nag_stop(struct sweets_compositor *compositor) {
	struct sweets_config_error_nag *nag = compositor->config_error_nag;
	if (nag == NULL) {
		return;
	}
	compositor->config_error_nag = NULL;
	sweets_pipe_writer_destroy(nag->writer);
	nag->writer = NULL;
	sweets_process_child_terminate(nag->child, SWEETS_NAG_TERM_GRACE_MS);
}

static void nag_spawn(struct sweets_compositor *compositor, const char *text) {
	char path[PATH_MAX];
	if (!nag_resolve_path(path)) {
		wlr_log(WLR_ERROR,
			"config error bar: sweetnag executable missing");
		return;
	}

	size_t message_len = 0;
	bool truncated = false;
	char *message = sweets_config_error_display_copy(
		text, &message_len, &truncated);
	if (message == NULL) {
		wlr_log(WLR_ERROR,
			"config error bar: message allocation failed");
		return;
	}
	if (truncated) {
		wlr_log(WLR_INFO,
			"config error bar: displayed message truncated to %zu "
			"bytes",
			SWEETS_CONFIG_ERROR_DISPLAY_MAX);
	}

	int pipe_fds[2];
	if (pipe2(pipe_fds, O_CLOEXEC | O_NONBLOCK) < 0) {
		wlr_log(WLR_ERROR, "config error bar: pipe failed: %s",
			strerror(errno));
		free(message);
		return;
	}
	struct sweets_pipe_writer *writer = sweets_pipe_writer_create(
		compositor->event_loop, pipe_fds[1], message, message_len);
	if (writer == NULL) {
		wlr_log(WLR_ERROR, "config error bar: pipe monitor failed");
		close(pipe_fds[0]);
		return;
	}

	struct sweets_config_error_nag *nag = calloc(1, sizeof(*nag));
	if (nag == NULL) {
		sweets_pipe_writer_destroy(writer);
		close(pipe_fds[0]);
		return;
	}
	nag->compositor = compositor;
	nag->writer = writer;

	char background[10];
	char foreground[10];
	char accent[10];
	color_hex(background, compositor->config->notify_background);
	color_hex(foreground, compositor->config->notify_text);
	color_hex(accent, compositor->config->notify_accent);
	const char *argv[12];
	size_t argc = 0;
	argv[argc++] = path;
	argv[argc++] = "--bg";
	argv[argc++] = background;
	argv[argc++] = "--text";
	argv[argc++] = foreground;
	argv[argc++] = "--accent";
	argv[argc++] = accent;
	if (compositor->config->notify_font != NULL &&
		compositor->config->notify_font[0] != '\0') {
		argv[argc++] = "--font";
		argv[argc++] = compositor->config->notify_font;
	}
	argv[argc] = NULL;

	const struct sweets_spawn_options options = {
		.stdin_fd = pipe_fds[0],
		.terminate_on_shutdown = true,
		.on_exit = nag_handle_exit,
		.data = nag,
	};
	nag->child = sweets_process_spawn_argv(
		compositor->processes, argv, &options);
	close(pipe_fds[0]);
	if (nag->child == NULL) {
		sweets_pipe_writer_destroy(writer);
		free(nag);
		return;
	}
	compositor->config_error_nag = nag;
}

void sweets_config_error_notify(struct sweets_compositor *compositor) {
	nag_stop(compositor);
	const struct sweets_config_error *error = &compositor->config_error;
	if (error->set && error->message != NULL) {
		nag_spawn(compositor, error->message);
	}
}

void sweets_config_error_notify_dismiss(struct sweets_compositor *compositor) {
	nag_stop(compositor);
}

void sweets_config_error_notify_finish(struct sweets_compositor *compositor) {
	nag_stop(compositor);
}
