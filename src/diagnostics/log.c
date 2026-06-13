#include <fcntl.h>
#include <limits.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "sweets/log.h"

static int g_log_fd = -1;
static enum wlr_log_importance g_level = WLR_INFO;

static const char *importance_str(enum wlr_log_importance importance) {
	switch (importance) {
	case WLR_ERROR:
		return "ERROR";
	case WLR_INFO:
		return "INFO";
	case WLR_DEBUG:
		return "DEBUG";
	default:
		return "?";
	}
}

// The single sink: timestamp + level label + message, to stderr and the file
static void emit(const char *level, const char *msg) {
	struct timespec ts;
	clock_gettime(CLOCK_REALTIME, &ts);
	struct tm tm;
	localtime_r(&ts.tv_sec, &tm);
	char stamp[24];
	strftime(stamp, sizeof(stamp), "%Y-%m-%d %H:%M:%S", &tm);
	long ms = ts.tv_nsec / 1000000;

	fprintf(stderr, "%s.%03ld [%s] %s\n", stamp, ms, level, msg);
	if (g_log_fd >= 0) {
		dprintf(g_log_fd, "%s.%03ld [%s] %s\n", stamp, ms, level, msg);
	}
}

// wlroots filters by level before calling us, so just format and fan out. The
// fmt already carries the "[file:line]" prefix added by the wlr_log macro
static void log_callback(
	enum wlr_log_importance importance, const char *fmt, va_list args) {
	char msg[2048];
	vsnprintf(msg, sizeof(msg), fmt, args);
	emit(importance_str(importance), msg);
}

void sweets_log_warn_impl(const char *fmt, ...) {
	// WARN sits between ERROR and INFO; show it at INFO verbosity and
	// above
	if (g_level < WLR_INFO) {
		return;
	}
	char msg[2048];
	va_list args;
	va_start(args, fmt);
	vsnprintf(msg, sizeof(msg), fmt, args);
	va_end(args);
	emit("WARN", msg);
}

// Best-effort `mkdir -p` of every directory component leading to `path`
static void make_parent_dirs(const char *path) {
	char tmp[PATH_MAX];
	if (strlen(path) >= sizeof(tmp)) {
		return;
	}
	memcpy(tmp, path, strlen(path) + 1);
	for (char *p = tmp + 1; *p != '\0'; p++) {
		if (*p == '/') {
			*p = '\0';
			mkdir(tmp, 0700);
			*p = '/';
		}
	}
}

static bool default_log_path(char *buf, size_t len) {
	const char *state = getenv("XDG_STATE_HOME");
	if (state != NULL && state[0] != '\0') {
		snprintf(buf, len, "%s/sweets/sweets.log", state);
		return true;
	}
	const char *home = getenv("HOME");
	if (home != NULL && home[0] != '\0') {
		snprintf(buf, len, "%s/.local/state/sweets/sweets.log", home);
		return true;
	}
	return false;
}

void sweets_log_init(enum wlr_log_importance level, const char *path) {
	g_level = level;
	char buf[PATH_MAX];
	if (path == NULL && default_log_path(buf, sizeof(buf))) {
		path = buf;
	}

	if (path != NULL) {
		make_parent_dirs(path);
		g_log_fd = open(
			path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0644);
		if (g_log_fd < 0) {
			fprintf(stderr, "sweets: cannot open log file %s\n",
				path);
		}
	}

	wlr_log_init(level, log_callback);
	if (g_log_fd >= 0) {
		wlr_log(WLR_INFO, "logging to %s", path);
	}
}

int sweets_log_fd(void) {
	return g_log_fd;
}

void sweets_log_finish(void) {
	if (g_log_fd >= 0) {
		close(g_log_fd);
		g_log_fd = -1;
	}
}
