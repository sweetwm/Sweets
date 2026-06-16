#ifndef SWEETS_LOG_H
#define SWEETS_LOG_H

#include <wlr/util/log.h>

// Initialize timestamped stderr and file logging
// NULL `path` uses the default XDG state path
void sweets_log_init(enum wlr_log_importance level, const char *path);

// Log file fd for the crash handler, or -1
int sweets_log_fd(void);

// Close the log file
void sweets_log_finish(void);

// WARN level wlroots lacks; visible at INFO verbosity or above
void sweets_log_warn_impl(const char *fmt, ...)
	__attribute__((__format__(printf, 1, 2)));
#define sweets_log_warn(fmt, ...)                                              \
	sweets_log_warn_impl("[%s:%d] " fmt, __FILE__, __LINE__, ##__VA_ARGS__)

#endif
