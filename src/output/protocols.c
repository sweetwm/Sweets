#include "output/protocols.h"

#include <wlr/types/wlr_gamma_control_v1.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_power_management_v1.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "output/output.h"

// --- gamma control ---

bool sweets_output_gamma_init(struct sweets_compositor *compositor) {
	compositor->gamma_control_manager =
		wlr_gamma_control_manager_v1_create(compositor->wl_display);
	if (compositor->gamma_control_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create gamma-control manager");
		return false;
	}

	wlr_scene_set_gamma_control_manager_v1(
		compositor->scene, compositor->gamma_control_manager);
	return true;
}

void sweets_output_gamma_finish(struct sweets_compositor *compositor) {
	compositor->gamma_control_manager = NULL;
}

// --- output power ---

static void output_power_handle_set_mode(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, output_power_set_mode);
	const struct wlr_output_power_v1_set_mode_event *event = data;
	struct sweets_output *output =
		sweets_output_from_wlr(compositor, event->output);
	if (output == NULL) {
		wlr_log(WLR_ERROR,
			"output power request for unmanaged output ignored");
		return;
	}

	bool enabled = false;
	switch (event->mode) {
	case ZWLR_OUTPUT_POWER_V1_MODE_OFF:
		enabled = false;
		break;
	case ZWLR_OUTPUT_POWER_V1_MODE_ON:
		enabled = true;
		break;
	default:
		wlr_log(WLR_ERROR, "invalid output power mode %u", event->mode);
		return;
	}
	if (!sweets_output_set_enabled(compositor, output, enabled)) {
		wlr_log(WLR_ERROR, "failed to set output %s power %s",
			output->wlr_output->name, enabled ? "on" : "off");
		return;
	}
	wlr_log(WLR_INFO, "output %s power %s", output->wlr_output->name,
		enabled ? "on" : "off");
}

static void output_power_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, output_power_destroy);
	wl_list_remove(&compositor->output_power_set_mode.link);
	wl_list_remove(&compositor->output_power_destroy.link);
	wl_list_init(&compositor->output_power_set_mode.link);
	wl_list_init(&compositor->output_power_destroy.link);
	compositor->output_power_manager = NULL;
}

bool sweets_output_power_init(struct sweets_compositor *compositor) {
	compositor->output_power_manager =
		wlr_output_power_manager_v1_create(compositor->wl_display);
	if (compositor->output_power_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create output power manager");
		return false;
	}

	compositor->output_power_set_mode.notify = output_power_handle_set_mode;
	wl_signal_add(&compositor->output_power_manager->events.set_mode,
		&compositor->output_power_set_mode);
	compositor->output_power_destroy.notify = output_power_handle_destroy;
	wl_signal_add(&compositor->output_power_manager->events.destroy,
		&compositor->output_power_destroy);
	return true;
}

void sweets_output_power_finish(struct sweets_compositor *compositor) {
	if (compositor->output_power_manager == NULL) {
		return;
	}
	wl_list_remove(&compositor->output_power_set_mode.link);
	wl_list_remove(&compositor->output_power_destroy.link);
	wl_list_init(&compositor->output_power_set_mode.link);
	wl_list_init(&compositor->output_power_destroy.link);
	compositor->output_power_manager = NULL;
}
