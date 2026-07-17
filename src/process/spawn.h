#ifndef SWEETS_PROCESS_SPAWN_H
#define SWEETS_PROCESS_SPAWN_H

#include <stdbool.h>

#include "process/supervisor.h"

struct sweets_spawn_options {
	int stdin_fd;
	bool terminate_on_shutdown;
	sweets_process_exit_func on_exit;
	void *data;
};

struct sweets_process_child *sweets_process_spawn_argv(
	struct sweets_process_supervisor *supervisor, const char *const argv[],
	const struct sweets_spawn_options *options);

bool sweets_spawn_detached(
	struct sweets_process_supervisor *supervisor, const char *cmd);

bool sweets_spawn_detached_argv(
	struct sweets_process_supervisor *supervisor, const char *const argv[]);

bool sweets_spawn_supervised(
	struct sweets_process_supervisor *supervisor, const char *cmd);

#endif
