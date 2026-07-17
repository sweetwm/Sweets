#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "process/startup.h"
#include "session/session.h"

struct startup_batch {
	struct sweets_compositor *compositor;
	char **commands;
	size_t count;
};

static void startup_batch_destroy(struct startup_batch *batch) {
	if (batch == NULL) {
		return;
	}
	if (batch->commands != NULL) {
		for (size_t i = 0; i < batch->count; i++) {
			free(batch->commands[i]);
		}
	}
	free((void *)batch->commands);
	free(batch);
}

static struct startup_batch *startup_batch_create(
	struct sweets_compositor *compositor) {
	const struct sweets_config *config = compositor->config;
	struct startup_batch *batch = calloc(1, sizeof(*batch));
	if (batch == NULL) {
		return NULL;
	}
	batch->compositor = compositor;
	batch->count = config->startup_command_count;
	if (batch->count == 0) {
		return batch;
	}
	batch->commands =
		(char **)calloc(batch->count, sizeof(*batch->commands));
	if (batch->commands == NULL) {
		startup_batch_destroy(batch);
		return NULL;
	}
	for (size_t i = 0; i < batch->count; i++) {
		batch->commands[i] =
			strdup(config->startup_commands[i].command);
		if (batch->commands[i] == NULL) {
			startup_batch_destroy(batch);
			return NULL;
		}
	}
	return batch;
}

static void startup_after_reset(void *data, int status) {
	struct startup_batch *batch = data;
	struct sweets_compositor *compositor = batch->compositor;
	if (!compositor->shutting_down) {
		for (size_t i = 0; i < batch->count; i++) {
			sweets_session_spawn_autostart(
				compositor, batch->commands[i]);
		}
	}
	startup_batch_destroy(batch);
}

void sweets_startup_run(struct sweets_compositor *compositor) {
	struct startup_batch *batch = startup_batch_create(compositor);
	if (batch == NULL) {
		wlr_log(WLR_ERROR, "failed to copy exec_once commands");
		sweets_session_reset_autostart(compositor, NULL, NULL);
		return;
	}

	if (batch->count > 0) {
		wlr_log(WLR_INFO, "running %zu exec_once command%s",
			batch->count, batch->count == 1 ? "" : "s");
	}
	sweets_session_reset_autostart(compositor, startup_after_reset, batch);
}
