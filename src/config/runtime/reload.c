#include "config/reload.h"

#include <stdbool.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "notify/config_error.h"
#include "output/output.h"
#include "workspace/workspace.h"

bool sweets_config_reload(struct sweets_compositor *compositor) {
	struct sweets_config *fresh =
		sweets_config_load_report(NULL, &compositor->config_error);
	if (fresh == NULL) {
		wlr_log(WLR_ERROR, "config reload failed; keeping current");
		sweets_config_error_notify(compositor);
		sweets_config_watch_note_reload(compositor);
		return false;
	}
	if (!sweets_config_apply_env(fresh)) {
		wlr_log(WLR_ERROR, "config env apply failed; keeping current");
		sweets_config_error_set(&compositor->config_error, NULL,
			"failed to apply configured environment");
		sweets_config_error_notify(compositor);
		sweets_config_destroy(fresh);
		sweets_config_watch_note_reload(compositor);
		return false;
	}
	sweets_config_destroy(compositor->config);
	compositor->config = fresh;
	sweets_keybindings_reset(compositor);
	sweets_output_apply_config(compositor);
	sweets_workspace_apply_config(compositor);
	sweets_keyboard_apply_config(compositor);
	sweets_cursor_apply_config(compositor);
	sweets_libinput_apply_config(compositor);
	sweets_config_error_clear(&compositor->config_error);
	sweets_config_error_notify(compositor); // clears any visible error bar
	wlr_log(WLR_INFO, "config reloaded");
	sweets_config_watch_note_reload(compositor);
	return true;
}
