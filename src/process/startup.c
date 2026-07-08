#include <stddef.h>
#include <wlr/util/log.h>

#include "config/config.h"
#include "process/startup.h"
#include "session/session.h"

void sweets_startup_run(const struct sweets_config *config) {
	sweets_session_reset_autostart();

	if (config->startup_command_count == 0) {
		return;
	}

	wlr_log(WLR_INFO, "running %zu exec_once command%s",
		config->startup_command_count,
		config->startup_command_count == 1 ? "" : "s");
	for (size_t i = 0; i < config->startup_command_count; i++) {
		sweets_session_spawn_autostart(
			config->startup_commands[i].command);
	}
}
