#include <stddef.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "process/startup.h"
#include "session/session.h"

void sweets_startup_run(struct sweets_compositor *compositor) {
	const struct sweets_config *config = compositor->config;
	sweets_session_reset_autostart(compositor);

	if (config->startup_command_count == 0) {
		return;
	}

	wlr_log(WLR_INFO, "running %zu exec_once command%s",
		config->startup_command_count,
		config->startup_command_count == 1 ? "" : "s");
	for (size_t i = 0; i < config->startup_command_count; i++) {
		sweets_session_spawn_autostart(
			compositor, config->startup_commands[i].command);
	}
}
