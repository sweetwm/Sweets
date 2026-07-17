#include "output/output.h"

#include <string.h>
#include <wlr/types/wlr_output.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/layout.h"
#include "output/configure.h"
#include "output/management.h"
#include "scene/background.h"
#include "session/lock.h"
#include "shell/layer_shell.h"
#include "workspace/special.h"

void sweets_output_refresh_layout(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		sweets_session_lock_reconfigure_output(compositor, output);
		sweets_layer_arrange(output);
	}
	sweets_background_update(compositor);
	sweets_special_workspace_update(compositor);
	sweets_layout_arrange(compositor);
}

void sweets_output_apply_config(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		sweets_output_commit_configured_state(
			compositor, output->wlr_output);
		sweets_output_place(compositor, output->wlr_output);
	}
	sweets_output_refresh_layout(compositor);
	sweets_output_management_publish(compositor);
}

bool sweets_output_reconfigure(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	bool committed = sweets_output_commit_configured_state(
		compositor, output->wlr_output);
	sweets_output_place(compositor, output->wlr_output);
	sweets_output_refresh_layout(compositor);
	sweets_output_management_publish(compositor);
	return committed;
}

struct sweets_output *sweets_output_from_wlr(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	if (wlr_output == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output->wlr_output == wlr_output) {
			return output;
		}
	}
	return NULL;
}

void sweets_output_schedule_frame(struct sweets_output *output) {
	if (output == NULL || output->wlr_output == NULL) {
		return;
	}
	wlr_output_schedule_frame(output->wlr_output);
}

bool sweets_output_set_enabled(struct sweets_compositor *compositor,
	struct sweets_output *output, bool enabled) {
	struct sweets_monitor_config *monitor = sweets_config_monitor_mut(
		compositor->config, output->wlr_output->name);
	if (monitor == NULL) {
		return false;
	}
	sweets_monitor_config_set_enabled(monitor, enabled);
	return sweets_output_reconfigure(compositor, output);
}

struct sweets_output *sweets_output_by_name(
	struct sweets_compositor *compositor, const char *name) {
	if (name == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (strcmp(output->wlr_output->name, name) == 0) {
			return output;
		}
	}
	return NULL;
}
