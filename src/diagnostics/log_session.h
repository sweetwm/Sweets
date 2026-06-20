#ifndef SWEETS_LOG_SESSION_H
#define SWEETS_LOG_SESSION_H

#include <limits.h>
#include <stdbool.h>
#include <stddef.h>

#define SWEETS_LOG_SESSION_COUNT 10U
#define SWEETS_LOG_SESSION_MAX_BYTES ((size_t)20 * 1024U * 1024U)

struct sweets_log_session {
	int fd;
	char path[PATH_MAX];
	bool latest_updated;
	bool cleanup_complete;
};

// Create a private per-session log below state_dir and refresh sweets.log
bool sweets_log_session_open(
	const char *state_dir, struct sweets_log_session *session);

#endif
