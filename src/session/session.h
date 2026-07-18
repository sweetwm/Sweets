#ifndef SWEETS_SESSION_SESSION_H
#define SWEETS_SESSION_SESSION_H

#include <stdbool.h>

#include "process/supervisor.h"

struct sweets_compositor;

// True when launched as a real login session through sweets-session
bool sweets_session_managed(void);

void sweets_session_start(struct sweets_compositor *compositor);
void sweets_session_stop(struct sweets_compositor *compositor);

void sweets_session_spawn_autostart(
	struct sweets_compositor *compositor, const char *cmd);

void sweets_session_reset_autostart(struct sweets_compositor *compositor,
	sweets_process_exit_func on_complete, void *data);

#endif
