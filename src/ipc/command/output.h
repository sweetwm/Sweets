#ifndef SWEETS_IPC_OUTPUT_COMMAND_H
#define SWEETS_IPC_OUTPUT_COMMAND_H

#include <stdbool.h>
#include <stdio.h>

struct sweets_compositor;

void sweets_ipc_cmd_output(struct sweets_compositor *compositor,
	const char *name, char **save, bool json, FILE *out);

#endif
