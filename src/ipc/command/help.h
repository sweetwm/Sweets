#ifndef SWEETS_IPC_HELP_COMMAND_H
#define SWEETS_IPC_HELP_COMMAND_H

#include <stdbool.h>
#include <stdio.h>

void sweets_ipc_cmd_help(const char *name, bool json, FILE *out);

#endif
