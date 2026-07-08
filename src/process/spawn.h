#ifndef SWEETS_PROCESS_SPAWN_H
#define SWEETS_PROCESS_SPAWN_H

void sweets_spawn_detached(const char *cmd);

void sweets_spawn_detached_argv(const char *const argv[]);

void sweets_spawn_sync(const char *cmd);

#endif
