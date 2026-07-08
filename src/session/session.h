#ifndef SWEETS_SESSION_SESSION_H
#define SWEETS_SESSION_SESSION_H

#include <stdbool.h>

struct sweets_compositor;

// True when launched under the systemd user session (SWEETS_SESSION=1)
bool sweets_session_managed(void);

void sweets_session_start(struct sweets_compositor *compositor);
void sweets_session_stop(struct sweets_compositor *compositor);

void sweets_session_spawn_autostart(const char *cmd);

// Kill any autostart slice left by a crashed prior session; call once before
// spawning this session's autostarts
void sweets_session_reset_autostart(void);

#endif
