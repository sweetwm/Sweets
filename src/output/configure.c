#include "output/configure.h"

#include <limits.h>
#include <stdlib.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/log.h"

static const struct sweets_monitor_config *monitor_config_for(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	return sweets_config_find_monitor(compositor->config, wlr_output->name);
}

static struct wlr_output_mode *select_configured_mode(
	struct wlr_output *wlr_output,
	const struct sweets_monitor_config *monitor) {
	struct wlr_output_mode *mode;
	struct wlr_output_mode *best = NULL;
	int best_diff = INT_MAX;
	wl_list_for_each (mode, &wlr_output->modes, link) {
		if (mode->width != monitor->width ||
			mode->height != monitor->height) {
			continue;
		}
		if (monitor->refresh_mhz == 0) {
			if (best == NULL || mode->refresh > best->refresh) {
				best = mode;
			}
			continue;
		}
		int diff = abs(mode->refresh - monitor->refresh_mhz);
		if (diff < best_diff) {
			best_diff = diff;
			best = mode;
		}
	}
	return best;
}

static void set_configured_mode(struct wlr_output_state *state,
	struct wlr_output *wlr_output,
	const struct sweets_monitor_config *monitor) {
	if (monitor != NULL && monitor->has_mode) {
		if (wl_list_empty(&wlr_output->modes)) {
			wlr_output_state_set_custom_mode(state, monitor->width,
				monitor->height, monitor->refresh_mhz);
			return;
		}
		struct wlr_output_mode *mode =
			select_configured_mode(wlr_output, monitor);
		if (mode != NULL) {
			wlr_output_state_set_mode(state, mode);
			return;
		}
		wlr_log(WLR_ERROR,
			"configured mode %dx%d@%.3fHz unavailable for %s; "
			"using preferred mode",
			monitor->width, monitor->height,
			monitor->refresh_mhz / 1000.0, wlr_output->name);
	}

	struct wlr_output_mode *mode = wlr_output_preferred_mode(wlr_output);
	if (mode != NULL) {
		wlr_output_state_set_mode(state, mode);
	} else {
		sweets_log_warn(
			"output %s has no preferred mode", wlr_output->name);
	}
}

static void build_output_state(struct wlr_output_state *state,
	struct wlr_output *wlr_output,
	const struct sweets_monitor_config *monitor, bool allow_adaptive_sync) {
	bool enable =
		monitor == NULL || !monitor->has_enabled || monitor->enabled;
	wlr_output_state_set_enabled(state, enable);
	if (!enable) {
		return;
	}
	set_configured_mode(state, wlr_output, monitor);
	if (monitor != NULL && monitor->has_scale) {
		wlr_output_state_set_scale(state, monitor->scale);
	}
	if (monitor != NULL && monitor->has_transform) {
		wlr_output_state_set_transform(state, monitor->transform);
	}
	if (allow_adaptive_sync && monitor != NULL &&
		monitor->has_adaptive_sync &&
		wlr_output->adaptive_sync_supported) {
		wlr_output_state_set_adaptive_sync_enabled(
			state, monitor->adaptive_sync);
	}
}

bool sweets_output_commit_configured_state(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	const struct sweets_monitor_config *monitor =
		monitor_config_for(compositor, wlr_output);

	bool want_adaptive_sync = monitor != NULL &&
				  monitor->has_adaptive_sync &&
				  monitor->adaptive_sync;
	if (want_adaptive_sync && !wlr_output->adaptive_sync_supported) {
		sweets_log_warn("output %s does not support adaptive sync",
			wlr_output->name);
	}

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	build_output_state(&state, wlr_output, monitor, true);
	bool committed = wlr_output_commit_state(wlr_output, &state);
	wlr_output_state_finish(&state);

	if (!committed && monitor != NULL && monitor->has_adaptive_sync &&
		wlr_output->adaptive_sync_supported) {
		sweets_log_warn(
			"output %s rejected adaptive sync; retrying without",
			wlr_output->name);
		wlr_output_state_init(&state);
		build_output_state(&state, wlr_output, monitor, false);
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
