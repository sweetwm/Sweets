#ifndef SWEETS_IPC_INPUT_COMMAND_H
#define SWEETS_IPC_INPUT_COMMAND_H

#include <stdbool.h>
#include <stdio.h>

struct sweets_compositor;

void sweets_ipc_cmd_input(struct sweets_compositor *compositor,
	const char *name, const char *rest, bool json, FILE *out);

#endif
