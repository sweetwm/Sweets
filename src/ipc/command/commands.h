#ifndef SWEETS_IPC_COMMANDS_H
#define SWEETS_IPC_COMMANDS_H

#include <stdbool.h>
#include <stdio.h>

struct sweets_compositor;

void sweets_ipc_cmd_action(struct sweets_compositor *compositor,
	const char *name, char **save, FILE *out);

void sweets_ipc_cmd_help(const char *name, bool json, FILE *out);

void sweets_ipc_cmd_input(struct sweets_compositor *compositor,
	const char *name, const char *rest, bool json, FILE *out);

void sweets_ipc_cmd_output(struct sweets_compositor *compositor,
	const char *name, char **save, bool json, FILE *out);

#endif
