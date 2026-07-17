#include "output/config_state.h"

#include <limits.h>
#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/types/wlr_output.h>
#include <wlr/util/log.h>

#include "config/config.h"

static struct wlr_output_mode *select_configured_mode(struct wlr_output *output,
	const struct sweets_monitor_config *monitor) {
	struct wlr_output_mode *mode;
	struct wlr_output_mode *best = NULL;
	int best_diff = INT_MAX;
	wl_list_for_each (mode, &output->modes, link) {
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

static bool set_configured_mode(struct wlr_output_state *state,
	struct wlr_output *output, const struct sweets_monitor_config *monitor,
	bool strict) {
	if (monitor != NULL && monitor->has_mode) {
		if (wl_list_empty(&output->modes)) {
			wlr_output_state_set_custom_mode(state, monitor->width,
				monitor->height, monitor->refresh_mhz);
			return true;
		}
		struct wlr_output_mode *mode =
			select_configured_mode(output, monitor);
		if (mode != NULL) {
			wlr_output_state_set_mode(state, mode);
			return true;
		}
		wlr_log(strict ? WLR_ERROR : WLR_INFO,
			"configured mode %dx%d@%.3fHz unavailable for %s",
			monitor->width, monitor->height,
			monitor->refresh_mhz / 1000.0, output->name);
		if (strict) {
			return false;
		}
	}

	struct wlr_output_mode *mode = wlr_output_preferred_mode(output);
	if (mode != NULL) {
		wlr_output_state_set_mode(state, mode);
	} else {
		wlr_log(WLR_INFO, "output %s has no preferred mode",
			output->name);
	}
	return true;
}

bool sweets_output_config_state_build(struct wlr_output_state *state,
	struct wlr_output *output, const struct sweets_monitor_config *monitor,
	bool strict) {
	bool enabled =
		monitor == NULL || !monitor->has_enabled || monitor->enabled;
	wlr_output_state_set_enabled(state, enabled);
	if (!enabled) {
		return true;
	}
	if (!set_configured_mode(state, output, monitor, strict)) {
		return false;
	}

	float scale =
		monitor != NULL && monitor->has_scale ? monitor->scale : 1.0f;
	wlr_output_state_set_scale(state, scale);
	enum wl_output_transform transform =
		monitor != NULL && monitor->has_transform
			? monitor->transform
			: WL_OUTPUT_TRANSFORM_NORMAL;
	wlr_output_state_set_transform(state, transform);

	bool adaptive_sync = monitor != NULL && monitor->has_adaptive_sync &&
			     monitor->adaptive_sync;
	if (adaptive_sync && !output->adaptive_sync_supported) {
		wlr_log(strict ? WLR_ERROR : WLR_INFO,
			"output %s does not support adaptive sync",
			output->name);
		return !strict;
	}
	if (output->adaptive_sync_supported) {
		wlr_output_state_set_adaptive_sync_enabled(
			state, adaptive_sync);
	}
	return true;
}
