#ifndef SWEETS_OUTPUT_CONFIG_STATE_H
#define SWEETS_OUTPUT_CONFIG_STATE_H

#include <stdbool.h>

struct sweets_monitor_config;
struct wlr_output;
struct wlr_output_state;

// Build a complete desired output state; strict rejects unavailable requests
bool sweets_output_config_state_build(struct wlr_output_state *state,
	struct wlr_output *output, const struct sweets_monitor_config *monitor,
	bool strict);

#endif
