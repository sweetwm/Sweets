#ifndef SWEETS_LOG_H
#define SWEETS_LOG_H

#include <wlr/util/log.h>

// Initialize logging at `level`: timestamped stderr, teed to a log file. NULL
// `path` uses the default XDG state path. File-open failure is non-fatal
void sweets_log_init(enum wlr_log_importance level, const char *path);

// The log file's fd, or -1. Async-signal-safe, so the crash handler can use it
int sweets_log_fd(void);

// Close the log file
void sweets_log_finish(void);

// WARN level wlroots lacks; visible at INFO verbosity or above
void sweets_log_warn_impl(const char *fmt, ...)
	__attribute__((__format__(printf, 1, 2)));
#define sweets_log_warn(fmt, ...)                                              \
	sweets_log_warn_impl("[%s:%d] " fmt, __FILE__, __LINE__, ##__VA_ARGS__)

#endif
