#include "output/output.h"

#include <stdlib.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_output.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/monitor_transaction.h"
#include "output/config_state.h"
#include "output/configure.h"
#include "output/management.h"

struct output_state_batch {
	struct wlr_backend_output_state *states;
	size_t len;
	size_t initialized;
};

static void state_batch_finish(struct output_state_batch *batch) {
	for (size_t i = 0; i < batch->initialized; i++) {
		wlr_output_state_finish(&batch->states[i].base);
	}
	free(batch->states);
	*batch = (struct output_state_batch){0};
}

static bool state_batch_allocate(struct output_state_batch *batch,
	struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		batch->len++;
	}
	if (batch->len == 0) {
		return true;
	}
	batch->states = calloc(batch->len, sizeof(*batch->states));
	if (batch->states == NULL) {
		wlr_log(WLR_ERROR,
			"failed to allocate output state transaction");
		return false;
	}
	return true;
}

static bool desired_state_batch(struct output_state_batch *batch,
	struct sweets_compositor *compositor,
	const struct sweets_config *config) {
	if (!state_batch_allocate(batch, compositor)) {
		return false;
	}
	size_t index = 0;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (index >= batch->len || batch->states == NULL) {
			wlr_log(WLR_ERROR,
				"output list changed during transaction");
			return false;
		}
		struct wlr_backend_output_state *state =
			&batch->states[index++];
		state->output = output->wlr_output;
		wlr_output_state_init(&state->base);
		batch->initialized++;
		const struct sweets_monitor_config *monitor =
			sweets_config_find_monitor(
				config, output->wlr_output->name);
		if (!sweets_output_config_state_build(
			    &state->base, output->wlr_output, monitor, true)) {
			return false;
		}
	}
	batch->len = index;
	return true;
}

static void current_state_build(
	struct wlr_output_state *state, struct wlr_output *output) {
	wlr_output_state_set_enabled(state, output->enabled);
	if (!output->enabled) {
		return;
	}
	if (output->current_mode != NULL) {
		wlr_output_state_set_mode(state, output->current_mode);
	} else {
		wlr_output_state_set_custom_mode(
			state, output->width, output->height, output->refresh);
	}
	wlr_output_state_set_scale(state, output->scale);
	wlr_output_state_set_transform(state, output->transform);
	if (output->adaptive_sync_supported) {
		wlr_output_state_set_adaptive_sync_enabled(
			state, output->adaptive_sync_status ==
				       WLR_OUTPUT_ADAPTIVE_SYNC_ENABLED);
	}
}

static bool current_state_batch(struct output_state_batch *batch,
	struct sweets_compositor *compositor) {
	if (!state_batch_allocate(batch, compositor)) {
		return false;
	}
	size_t index = 0;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (index >= batch->len || batch->states == NULL) {
			wlr_log(WLR_ERROR,
				"output list changed during transaction");
			return false;
		}
		struct wlr_backend_output_state *state =
			&batch->states[index++];
		state->output = output->wlr_output;
		wlr_output_state_init(&state->base);
		batch->initialized++;
		current_state_build(&state->base, output->wlr_output);
	}
	batch->len = index;
	return true;
}

static void restore_state_batch(struct sweets_compositor *compositor,
	const struct output_state_batch *rollback) {
	if (rollback->len == 0) {
		return;
	}
	if (!wlr_backend_test(
		    compositor->backend, rollback->states, rollback->len) ||
		!wlr_backend_commit(
			compositor->backend, rollback->states, rollback->len)) {
		wlr_log(WLR_ERROR, "failed to restore outputs after "
				   "configuration failure");
	}
}

bool sweets_output_config_test_and_commit(struct sweets_compositor *compositor,
	const struct sweets_config *config) {
	struct output_state_batch desired = {0};
	if (!desired_state_batch(&desired, compositor, config)) {
		state_batch_finish(&desired);
		return false;
	}
	struct output_state_batch rollback = {0};
	if (!current_state_batch(&rollback, compositor)) {
		state_batch_finish(&desired);
		return false;
	}

	bool tested = desired.len == 0 || wlr_backend_test(compositor->backend,
						  desired.states, desired.len);
	bool committed =
		tested &&
		(desired.len == 0 || wlr_backend_commit(compositor->backend,
					     desired.states, desired.len));
	if (!tested) {
		wlr_log(WLR_ERROR, "output configuration transaction rejected");
	} else if (!committed) {
		wlr_log(WLR_ERROR, "output configuration transaction failed");
		restore_state_batch(compositor, &rollback);
	}
	state_batch_finish(&rollback);
	state_batch_finish(&desired);
	return committed;
}

bool sweets_output_monitor_test_and_commit(struct sweets_output *output,
	const struct sweets_monitor_config *monitor) {
	struct wlr_output_state state;
	wlr_output_state_init(&state);
	bool valid = sweets_output_config_state_build(
		&state, output->wlr_output, monitor, true);
	bool committed = valid &&
			 wlr_output_test_state(output->wlr_output, &state) &&
			 wlr_output_commit_state(output->wlr_output, &state);
	wlr_output_state_finish(&state);
	if (!committed) {
		wlr_log(WLR_ERROR, "output %s rejected configured state",
			output->wlr_output->name);
	}
	return committed;
}

void sweets_output_config_publish(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		sweets_output_place(compositor, output->wlr_output);
	}
	sweets_output_refresh_layout(compositor);
	sweets_output_management_publish(compositor);
}

void sweets_output_monitor_publish(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	sweets_output_place(compositor, output->wlr_output);
	sweets_output_refresh_layout(compositor);
	sweets_output_management_publish(compositor);
}

bool sweets_output_set_enabled_deferred(struct sweets_compositor *compositor,
	struct sweets_output *output, bool enabled) {
	struct sweets_monitor_transaction transaction;
	if (!sweets_monitor_transaction_init(
		    &transaction, compositor->config)) {
		return false;
	}
	struct sweets_config *staged =
		sweets_monitor_transaction_config(&transaction);
	struct sweets_monitor_config *monitor =
		sweets_config_monitor_mut(staged, output->wlr_output->name);
	if (monitor == NULL) {
		sweets_monitor_transaction_finish(&transaction);
		return false;
	}
	sweets_monitor_config_set_enabled(monitor, enabled);
	if (!sweets_output_monitor_test_and_commit(output, monitor)) {
		sweets_monitor_transaction_finish(&transaction);
		return false;
	}
	sweets_monitor_transaction_commit(&transaction);
	return true;
}

bool sweets_output_set_enabled(struct sweets_compositor *compositor,
	struct sweets_output *output, bool enabled) {
	if (!sweets_output_set_enabled_deferred(compositor, output, enabled)) {
		return false;
	}
	sweets_output_monitor_publish(compositor, output);
	return true;
}
