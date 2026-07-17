#include "output/configure.h"

#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/log.h"
#include "output/config_state.h"

static const struct sweets_monitor_config *monitor_config_for(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	return sweets_config_find_monitor(compositor->config, wlr_output->name);
}

bool sweets_output_commit_configured_state(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	const struct sweets_monitor_config *monitor =
		monitor_config_for(compositor, wlr_output);

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	sweets_output_config_state_build(&state, wlr_output, monitor, false);
	bool committed = wlr_output_commit_state(wlr_output, &state);
	wlr_output_state_finish(&state);

	if (!committed && monitor != NULL && monitor->has_adaptive_sync &&
		wlr_output->adaptive_sync_supported) {
		sweets_log_warn(
			"output %s rejected adaptive sync; retrying without",
			wlr_output->name);
		struct sweets_monitor_config fallback = *monitor;
		fallback.adaptive_sync = false;
		wlr_output_state_init(&state);
		sweets_output_config_state_build(
			&state, wlr_output, &fallback, false);
		committed = wlr_output_commit_state(wlr_output, &state);
		wlr_output_state_finish(&state);
	}
	if (!committed) {
		wlr_log(WLR_ERROR, "failed to commit state for output %s",
			wlr_output->name);
		return false;
	}
	return true;
}

bool sweets_output_disable_unmanaged(struct wlr_output *wlr_output) {
	if (!wlr_output->enabled) {
		return true;
	}
	struct wlr_output_state state;
	wlr_output_state_init(&state);
	wlr_output_state_set_enabled(&state, false);
	bool committed = wlr_output_commit_state(wlr_output, &state);
	wlr_output_state_finish(&state);
	if (!committed) {
		wlr_log(WLR_ERROR, "failed to disable unmanaged output %s",
			wlr_output->name);
	}
	return committed;
}

struct wlr_output_layout_output *sweets_output_place(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	const struct sweets_monitor_config *monitor =
		monitor_config_for(compositor, wlr_output);
	struct wlr_output_layout_output *layout_output;
	if (monitor != NULL && monitor->has_position) {
		layout_output = wlr_output_layout_add(compositor->output_layout,
			wlr_output, monitor->x, monitor->y);
	} else {
		layout_output = wlr_output_layout_add_auto(
			compositor->output_layout, wlr_output);
	}

	struct wlr_scene_output *scene_output =
		wlr_scene_get_scene_output(compositor->scene, wlr_output);
	if (layout_output != NULL && scene_output != NULL) {
		wlr_scene_output_set_position(
			scene_output, layout_output->x, layout_output->y);
	}
	return layout_output;
}
