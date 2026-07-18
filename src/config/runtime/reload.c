#include "config/reload.h"

#include <stdbool.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/environment.h"
#include "config/monitor_compare.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "notify/config_error.h"
#include "output/output.h"
#include "scene/border.h"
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
	const char *radius_error = sweets_border_radius_unsupported_reason(
		compositor, fresh->border_radius);
	if (radius_error != NULL) {
		wlr_log(WLR_ERROR, "config reload failed: %s", radius_error);
		sweets_config_error_set(
			&compositor->config_error, NULL, radius_error);
		sweets_config_error_notify(compositor);
		sweets_config_destroy(fresh);
		sweets_config_watch_note_reload(compositor);
		return false;
	}
	bool border_radius_changed =
		fresh->border_radius != compositor->config->border_radius;
	bool monitor_rules_changed =
		!sweets_monitor_rules_equal(compositor->config, fresh);
	struct sweets_env_transaction env_transaction = {0};
	if (!sweets_env_transaction_start(
		    &env_transaction, compositor->config, fresh)) {
		wlr_log(WLR_ERROR, "config env apply failed; keeping current");
		sweets_env_transaction_finish(&env_transaction);
		sweets_config_error_set(&compositor->config_error, NULL,
			"failed to apply configured environment");
		sweets_config_error_notify(compositor);
		sweets_config_destroy(fresh);
		sweets_config_watch_note_reload(compositor);
		return false;
	}
	if (monitor_rules_changed &&
		!sweets_output_config_test_and_commit(compositor, fresh)) {
		wlr_log(WLR_ERROR,
			"config output apply failed; keeping current config");
		if (!sweets_env_transaction_rollback(&env_transaction)) {
			wlr_log(WLR_ERROR, "environment rollback failed after "
					   "output rejection");
		}
		sweets_env_transaction_finish(&env_transaction);
		sweets_config_error_set(&compositor->config_error, NULL,
			"output configuration rejected; kept current config");
		sweets_config_error_notify(compositor);
		sweets_config_destroy(fresh);
		sweets_config_watch_note_reload(compositor);
		return false;
	}
	struct sweets_config *old = compositor->config;
	compositor->config = fresh;
	sweets_env_transaction_commit(&env_transaction);
	sweets_env_transaction_finish(&env_transaction);
	sweets_config_destroy(old);
	sweets_keybindings_reset(compositor);
	if (monitor_rules_changed) {
		sweets_output_config_publish(compositor);
	}
	sweets_workspace_apply_config(compositor);
	if (border_radius_changed) {
		sweets_border_refresh_radius(compositor);
	}
	sweets_keyboard_apply_config(compositor);
	sweets_cursor_apply_config(compositor);
	sweets_libinput_apply_config(compositor);
	sweets_config_error_clear(&compositor->config_error);
	sweets_config_error_notify(compositor); // clears any visible error bar
	wlr_log(WLR_INFO, "config reloaded");
	sweets_config_watch_note_reload(compositor);
	return true;
}
