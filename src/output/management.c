#include "output/management.h"

#include <stdlib.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_output_management_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/monitor_transaction.h"
#include "output/output.h"

static bool head_state_valid(const struct wlr_output_head_v1_state *state) {
	if (!state->enabled) {
		return true;
	}
	struct sweets_monitor_config monitor = {0};
	if (state->transform < WL_OUTPUT_TRANSFORM_NORMAL ||
		state->transform > WL_OUTPUT_TRANSFORM_FLIPPED_270) {
		return false;
	}
	if (!sweets_monitor_config_set_scale(&monitor, state->scale)) {
		return false;
	}
	if (state->mode != NULL) {
		return sweets_monitor_config_set_mode(&monitor,
			state->mode->width, state->mode->height,
			state->mode->refresh);
	}
	return sweets_monitor_config_set_mode(&monitor,
		state->custom_mode.width, state->custom_mode.height,
		state->custom_mode.refresh);
}

static bool configuration_valid(struct sweets_compositor *compositor,
	const struct wlr_output_configuration_v1 *configuration) {
	struct wlr_output_configuration_head_v1 *head;
	wl_list_for_each (head, &configuration->heads, link) {
		if (sweets_output_from_wlr(compositor, head->state.output) ==
				NULL ||
			!head_state_valid(&head->state)) {
			return false;
		}
	}
	return true;
}

static bool configuration_supported(struct sweets_compositor *compositor,
	const struct wlr_output_configuration_v1 *configuration) {
	if (!configuration_valid(compositor, configuration)) {
		return false;
	}
	size_t states_len = 0;
	struct wlr_backend_output_state *states =
		wlr_output_configuration_v1_build_state(
			configuration, &states_len);
	if (states == NULL && states_len != 0) {
		return false;
	}
	bool supported =
		wlr_backend_test(compositor->backend, states, states_len);
	free(states);
	return supported;
}

static bool remember_head_state(struct sweets_config *config,
	const struct wlr_output_head_v1_state *state) {
	struct sweets_monitor_config *monitor =
		sweets_config_monitor_mut(config, state->output->name);
	if (monitor == NULL) {
		wlr_log(WLR_ERROR,
			"failed to remember output configuration for %s",
			state->output->name);
		return false;
	}
	if (!sweets_monitor_config_set_enabled(monitor, state->enabled) ||
		!sweets_monitor_config_set_position(
			monitor, state->x, state->y)) {
		return false;
	}
	if (!state->enabled) {
		return true;
	}
	if (!sweets_monitor_config_set_scale(monitor, state->scale) ||
		!sweets_monitor_config_set_transform(
			monitor, state->transform) ||
		!sweets_monitor_config_set_adaptive_sync(
			monitor, state->adaptive_sync_enabled)) {
		return false;
	}
	if (state->mode != NULL) {
		return sweets_monitor_config_set_mode(monitor,
			state->mode->width, state->mode->height,
			state->mode->refresh);
	}
	return sweets_monitor_config_set_mode(monitor, state->custom_mode.width,
		state->custom_mode.height, state->custom_mode.refresh);
}

static bool apply_configuration(struct sweets_compositor *compositor,
	struct wlr_output_configuration_v1 *configuration) {
	if (!configuration_supported(compositor, configuration)) {
		return false;
	}
	struct sweets_monitor_transaction transaction;
	if (!sweets_monitor_transaction_init(
		    &transaction, compositor->config)) {
		return false;
	}
	struct sweets_config *staged =
		sweets_monitor_transaction_config(&transaction);
	struct wlr_output_configuration_head_v1 *head;
	wl_list_for_each (head, &configuration->heads, link) {
		if (!remember_head_state(staged, &head->state)) {
			sweets_monitor_transaction_finish(&transaction);
			return false;
		}
	}

	size_t states_len = 0;
	struct wlr_backend_output_state *states =
		wlr_output_configuration_v1_build_state(
			configuration, &states_len);
	if (states == NULL && states_len != 0) {
		sweets_monitor_transaction_finish(&transaction);
		return false;
	}
	bool committed =
		wlr_backend_commit(compositor->backend, states, states_len);
	free(states);
	if (!committed) {
		sweets_monitor_transaction_finish(&transaction);
		return false;
	}

	sweets_monitor_transaction_commit(&transaction);
	wl_list_for_each (head, &configuration->heads, link) {
		wlr_output_layout_add(compositor->output_layout,
			head->state.output, head->state.x, head->state.y);
	}
	sweets_output_refresh_layout(compositor);
	return true;
}

static struct wlr_output_configuration_v1 *current_configuration(
	struct sweets_compositor *compositor) {
	struct wlr_output_configuration_v1 *configuration =
		wlr_output_configuration_v1_create();
	if (configuration == NULL) {
		return NULL;
	}

	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct wlr_output_configuration_head_v1 *head =
			wlr_output_configuration_head_v1_create(
				configuration, output->wlr_output);
		if (head == NULL) {
			wlr_output_configuration_v1_destroy(configuration);
			return NULL;
		}
		struct wlr_box box;
		wlr_output_layout_get_box(
			compositor->output_layout, output->wlr_output, &box);
		head->state.enabled = output->wlr_output->enabled;
		head->state.x = box.x;
		head->state.y = box.y;
	}
	return configuration;
}

void sweets_output_management_publish(struct sweets_compositor *compositor) {
	if (compositor->output_manager == NULL) {
		return;
	}
	struct wlr_output_configuration_v1 *configuration =
		current_configuration(compositor);
	if (configuration == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create output manager configuration");
		return;
	}
	wlr_output_manager_v1_set_configuration(
		compositor->output_manager, configuration);
}

static void handle_apply(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, output_manager_apply);
	struct wlr_output_configuration_v1 *configuration = data;
	if (apply_configuration(compositor, configuration)) {
		wlr_output_configuration_v1_send_succeeded(configuration);
		sweets_output_management_publish(compositor);
	} else {
		wlr_output_configuration_v1_send_failed(configuration);
	}
	wlr_output_configuration_v1_destroy(configuration);
}

static void handle_test(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, output_manager_test);
	struct wlr_output_configuration_v1 *configuration = data;
	if (configuration_supported(compositor, configuration)) {
		wlr_output_configuration_v1_send_succeeded(configuration);
	} else {
		wlr_output_configuration_v1_send_failed(configuration);
	}
	wlr_output_configuration_v1_destroy(configuration);
}

bool sweets_output_management_init(struct sweets_compositor *compositor) {
	compositor->output_manager =
		wlr_output_manager_v1_create(compositor->wl_display);
	if (compositor->output_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create output manager");
		return false;
	}
	compositor->output_manager_apply.notify = handle_apply;
	wl_signal_add(&compositor->output_manager->events.apply,
		&compositor->output_manager_apply);
	compositor->output_manager_test.notify = handle_test;
	wl_signal_add(&compositor->output_manager->events.test,
		&compositor->output_manager_test);
	return true;
}

void sweets_output_management_finish(struct sweets_compositor *compositor) {
	if (compositor->output_manager == NULL) {
		return;
	}
	wl_list_remove(&compositor->output_manager_apply.link);
	wl_list_remove(&compositor->output_manager_test.link);
	compositor->output_manager = NULL;
}
