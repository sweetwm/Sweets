#ifndef SWEETS_IPC_ACTION_COMMAND_H
#define SWEETS_IPC_ACTION_COMMAND_H

#include <stdio.h>

struct sweets_compositor;

// Dispatch "action <name> [arg...]"
void sweets_ipc_cmd_action(struct sweets_compositor *compositor,
	const char *name, char **save, FILE *out);

#endif
