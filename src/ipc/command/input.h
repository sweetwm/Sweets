#ifndef SWEETS_IPC_INPUT_COMMAND_H
#define SWEETS_IPC_INPUT_COMMAND_H

#include <stdio.h>

struct sweets_compositor;

void sweets_ipc_cmd_input(struct sweets_compositor *compositor,
	const char *name, const char *rest, FILE *out);

#endif
