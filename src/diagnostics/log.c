#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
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

#include "diagnostics/crash.h"
#include "diagnostics/log.h"
#include "diagnostics/log_session.h"

static int g_log_fd = -1;
static enum wlr_log_importance g_level = WLR_INFO;
static size_t g_log_bytes;
static bool g_log_size_limited;
static bool g_log_limit_reported;

#define SWEETS_DRM_EBUSY_LOG_LIMITS 8U
#define SWEETS_DRM_EBUSY_LOG_INTERVAL_MS 1000L

struct drm_ebusy_log_limit {
	char connector[32];
	struct timespec started_at;
	uint64_t suppressed;
};

static struct drm_ebusy_log_limit
	g_drm_ebusy_log_limits[SWEETS_DRM_EBUSY_LOG_LIMITS];
static bool g_suppress_next_drm_atomic_flags;

#define SWEETS_XCB_BADWINDOW_INTERVAL_MS 1000L
static struct timespec g_xcb_badwindow_started;
static uint64_t g_xcb_badwindow_suppressed;
static bool g_xcb_badwindow_seen;

static void emit(const char *level, const char *msg);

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

static bool parse_drm_ebusy_connector(
	const char *message, char *connector, size_t connector_len) {
	static const char prefix[] = "connector ";
	static const char suffix[] =
		": Atomic commit failed: Device or resource busy";
	const char *start = strstr(message, prefix);
	if (start == NULL) {
		return false;
	}
	start += sizeof(prefix) - 1;
	const char *end = strstr(start, suffix);
	if (end == NULL || end == start ||
		(size_t)(end - start) >= connector_len) {
		return false;
	}

	memcpy(connector, start, (size_t)(end - start));
	connector[end - start] = '\0';
	return true;
}

static bool is_drm_atomic_flags(const char *message) {
	return strstr(message, "(Atomic commit flags:") != NULL;
}

static long elapsed_ms(
	const struct timespec *start, const struct timespec *end) {
	return (end->tv_sec - start->tv_sec) * 1000L +
	       (end->tv_nsec - start->tv_nsec) / 1000000L;
}

// Keep the first DRM EBUSY error and periodically summarize repeats
static bool should_emit_drm_ebusy(const char *message) {
	char connector[sizeof(g_drm_ebusy_log_limits[0].connector)];
	if (!parse_drm_ebusy_connector(message, connector, sizeof(connector))) {
		return true;
	}

	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	struct drm_ebusy_log_limit *entry = NULL;
	for (size_t index = 0; index < SWEETS_DRM_EBUSY_LOG_LIMITS; index++) {
		struct drm_ebusy_log_limit *candidate =
			&g_drm_ebusy_log_limits[index];
		if (strcmp(candidate->connector, connector) == 0) {
			entry = candidate;
			break;
		}
		if (entry == NULL && candidate->connector[0] == '\0') {
			entry = candidate;
		}
	}
	if (entry == NULL) {
		return true;
	}
	if (entry->connector[0] == '\0') {
		snprintf(entry->connector, sizeof(entry->connector), "%s",
			connector);
		entry->started_at = now;
		return true;
	}
	if (elapsed_ms(&entry->started_at, &now) <
		SWEETS_DRM_EBUSY_LOG_INTERVAL_MS) {
		entry->suppressed++;
		return false;
	}

	if (entry->suppressed > 0) {
		char summary[192];
		snprintf(summary, sizeof(summary),
			"suppressed %" PRIu64
			" repeated DRM atomic-commit EBUSY errors for %s",
			entry->suppressed, entry->connector);
		emit("WARN", summary);
	}
	entry->started_at = now;
	entry->suppressed = 0;
	return true;
}

// A BadWindow xcb error from XWayland's window manager racing client teardown
static bool is_benign_xcb_error(const char *message) {
	return strstr(message, "xcb error:") != NULL &&
	       strstr(message, "code Window") != NULL;
}

// Keep the first benign xcb error per second and summarize the rest
static bool should_emit_xcb_badwindow(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	if (!g_xcb_badwindow_seen) {
		g_xcb_badwindow_seen = true;
		g_xcb_badwindow_started = now;
		g_xcb_badwindow_suppressed = 0;
		return true;
	}
	if (elapsed_ms(&g_xcb_badwindow_started, &now) <
		SWEETS_XCB_BADWINDOW_INTERVAL_MS) {
		g_xcb_badwindow_suppressed++;
		return false;
	}
	if (g_xcb_badwindow_suppressed > 0) {
		char summary[160];
		snprintf(summary, sizeof(summary),
			"suppressed %" PRIu64
			" more benign XWayland xcb BadWindow errors",
			g_xcb_badwindow_suppressed);
		emit("WARN", summary);
	}
	g_xcb_badwindow_started = now;
	g_xcb_badwindow_suppressed = 0;
	return true;
}

static void write_log_file(const char *line, size_t length) {
	if (g_log_fd < 0 || g_log_limit_reported) {
		return;
	}
	if (g_log_size_limited &&
		length > SWEETS_LOG_SESSION_MAX_BYTES - g_log_bytes) {
		fprintf(stderr, "sweets: session log reached its 20 MiB limit; "
				"continuing on stderr only\n");
		g_log_limit_reported = true;
		return;
	}

	size_t total = 0;
	while (total < length) {
		ssize_t written = write(g_log_fd, line + total, length - total);
		if (written > 0) {
			total += (size_t)written;
			continue;
		}
		if (written < 0 && errno == EINTR) {
			continue;
		}
		break;
	}
	if (g_log_size_limited) {
		g_log_bytes += total;
	}
}

// Single sink: timestamp + level + message, to stderr and the log file
static void emit(const char *level, const char *msg) {
	struct timespec ts;
	clock_gettime(CLOCK_REALTIME, &ts);
	struct tm tm;
	localtime_r(&ts.tv_sec, &tm);
	char stamp[24];
	strftime(stamp, sizeof(stamp), "%Y-%m-%d %H:%M:%S", &tm);
	long ms = ts.tv_nsec / 1000000;

	char line[2176];
	int length = snprintf(line, sizeof(line), "%s.%03ld [%s] %s\n", stamp,
		ms, level, msg);
	if (length < 0) {
		return;
	}
	size_t line_len = (size_t)length;
	if (line_len >= sizeof(line)) {
		line_len = sizeof(line) - 1;
	}
	fwrite(line, 1, line_len, stderr);
	write_log_file(line, line_len);
}

static void log_callback(
	enum wlr_log_importance importance, const char *fmt, va_list args) {
	char msg[2048];
	vsnprintf(msg, sizeof(msg), fmt, args);
	if (importance == WLR_ERROR) {
		// Downgrade and coalesce benign XWayland teardown-race errors
		if (is_benign_xcb_error(msg)) {
			if (should_emit_xcb_badwindow()) {
				emit("WARN", msg);
			}
			return;
		}
		char connector[sizeof(g_drm_ebusy_log_limits[0].connector)];
		bool ebusy = parse_drm_ebusy_connector(
			msg, connector, sizeof(connector));
		g_suppress_next_drm_atomic_flags = !should_emit_drm_ebusy(msg);
		if (g_suppress_next_drm_atomic_flags) {
			return;
		}
		if (ebusy) {
			emit("WARN", msg);
			return;
		}
	} else if (importance == WLR_DEBUG &&
		   g_suppress_next_drm_atomic_flags &&
		   is_drm_atomic_flags(msg)) {
		g_suppress_next_drm_atomic_flags = false;
		return;
	}
	emit(importance_str(importance), msg);
}

void sweets_log_warn_impl(const char *fmt, ...) {
	// WARN shows at INFO verbosity and above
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

// Best-effort `mkdir -p` of the parent directories of a custom log path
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

static bool default_state_dir(char *buf, size_t len) {
	const char *state = getenv("XDG_STATE_HOME");
	if (state != NULL && state[0] != '\0') {
		return snprintf(buf, len, "%s", state) < (int)len;
	}
	const char *home = getenv("HOME");
	if (home != NULL && home[0] != '\0') {
		return snprintf(buf, len, "%s/.local/state", home) < (int)len;
	}
	return false;
}

void sweets_log_init(enum wlr_log_importance level, const char *path) {
	g_level = level;
	// session must outlive the block: path may point into session.path
	struct sweets_log_session session;
	if (path == NULL) {
		char state_dir[PATH_MAX];
		if (default_state_dir(state_dir, sizeof(state_dir)) &&
			sweets_log_session_open(state_dir, &session)) {
			g_log_fd = session.fd;
			g_log_size_limited = true;
			path = session.path;
			if (!session.latest_updated) {
				fprintf(stderr, "sweets: could not update "
						"sweets.log alias\n");
			}
			if (!session.cleanup_complete) {
				fprintf(stderr, "sweets: could not fully prune "
						"old session logs\n");
			}
		} else {
			fprintf(stderr,
				"sweets: cannot open default session log\n");
		}
	} else {
		make_parent_dirs(path);
		g_log_fd = open(path,
			O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC | O_NOFOLLOW,
			0600);
		if (g_log_fd < 0) {
			fprintf(stderr, "sweets: cannot open log file %s\n",
				path);
		}
	}

	wlr_log_init(level, log_callback);
	sweets_crash_handler_set_log_fd(g_log_fd);
	if (g_log_fd >= 0) {
		wlr_log(WLR_INFO, "logging to %s", path);
	}
}

void sweets_log_finish(void) {
	sweets_crash_handler_set_log_fd(-1);
	if (g_log_fd >= 0) {
		close(g_log_fd);
		g_log_fd = -1;
	}
	g_log_bytes = 0;
	g_log_size_limited = false;
	g_log_limit_reported = false;
}
