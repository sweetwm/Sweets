#ifndef SWEETS_LOG_H
#define SWEETS_LOG_H

#include <wlr/util/log.h>

// Initialize logging at `level`. All output (ours and wlroots') is timestamped
// and written to stderr, and also teed to a log file. `path` selects the file;
// NULL uses the default XDG state path ($XDG_STATE_HOME or ~/.local/state).
// File-open failure is non-fatal (stderr-only). Calls wlr_log_init internally.
void sweets_log_init(enum wlr_log_importance level, const char *path);

// The open log file's fd, or -1. Reading it is async-signal-safe, so the crash
// handler can also write a backtrace into the log
int sweets_log_fd(void);

// Close the log file
void sweets_log_finish(void);

// wlroots has no WARN level (only ERROR/INFO/DEBUG). sweets_log_warn fills the
// gap for "recovered, but worth noticing" conditions: it shares the same sink
// and formatting and is visible whenever the level is INFO or more verbose.
void sweets_log_warn_impl(const char *fmt, ...)
	__attribute__((__format__(printf, 1, 2)));
#define sweets_log_warn(fmt, ...)                                              \
	sweets_log_warn_impl("[%s:%d] " fmt, __FILE__, __LINE__, ##__VA_ARGS__)

#endif
