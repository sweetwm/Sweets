#include <assert.h>
#include <stdbool.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_output.h>

#include "config/config.h"
#include "output/config_state.h"

struct test_output {
	struct wlr_output output;
	struct wlr_output_mode preferred;
	struct wlr_output_mode alternate;
};

static void test_output_init(struct test_output *test) {
	*test = (struct test_output){
		.output =
			{
				.name = "DP-1",
			},
		.preferred =
			{
				.width = 1920,
				.height = 1080,
				.refresh = 60000,
				.preferred = true,
			},
		.alternate =
			{
				.width = 1920,
				.height = 1080,
				.refresh = 120000,
			},
	};
	wl_list_init(&test->output.modes);
	wl_list_insert(&test->output.modes, &test->preferred.link);
	wl_list_insert(&test->output.modes, &test->alternate.link);
}

static void test_defaults_build_complete_state(void) {
	struct test_output test;
	test_output_init(&test);
	test.output.adaptive_sync_supported = true;

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	assert(sweets_output_config_state_build(
		&state, &test.output, NULL, true));
	assert(state.committed & WLR_OUTPUT_STATE_ENABLED);
	assert(state.committed & WLR_OUTPUT_STATE_MODE);
	assert(state.committed & WLR_OUTPUT_STATE_SCALE);
	assert(state.committed & WLR_OUTPUT_STATE_TRANSFORM);
	assert(state.committed & WLR_OUTPUT_STATE_ADAPTIVE_SYNC_ENABLED);
	assert(state.enabled);
	assert(state.mode == &test.preferred);
	assert(state.scale == 1.0f);
	assert(state.transform == WL_OUTPUT_TRANSFORM_NORMAL);
	assert(!state.adaptive_sync_enabled);
	wlr_output_state_finish(&state);
}

static void test_strict_mode_rejects_unavailable_size(void) {
	struct test_output test;
	test_output_init(&test);
	struct sweets_monitor_config monitor = {
		.has_mode = true,
		.width = 2560,
		.height = 1440,
		.refresh_mhz = 60000,
	};

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	assert(!sweets_output_config_state_build(
		&state, &test.output, &monitor, true));
	wlr_output_state_finish(&state);

	wlr_output_state_init(&state);
	assert(sweets_output_config_state_build(
		&state, &test.output, &monitor, false));
	assert(state.mode == &test.preferred);
	wlr_output_state_finish(&state);
}

static void test_mode_selects_closest_refresh(void) {
	struct test_output test;
	test_output_init(&test);
	struct sweets_monitor_config monitor = {
		.has_mode = true,
		.width = 1920,
		.height = 1080,
		.refresh_mhz = 119000,
	};

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	assert(sweets_output_config_state_build(
		&state, &test.output, &monitor, true));
	assert(state.mode == &test.alternate);
	wlr_output_state_finish(&state);
}

static void test_strict_adaptive_sync_rejects_unsupported(void) {
	struct test_output test;
	test_output_init(&test);
	struct sweets_monitor_config monitor = {
		.has_adaptive_sync = true,
		.adaptive_sync = true,
	};

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	assert(!sweets_output_config_state_build(
		&state, &test.output, &monitor, true));
	wlr_output_state_finish(&state);

	monitor.has_enabled = true;
	monitor.enabled = false;
	wlr_output_state_init(&state);
	assert(sweets_output_config_state_build(
		&state, &test.output, &monitor, true));
	assert(!state.enabled);
	wlr_output_state_finish(&state);
}

int main(void) {
	test_defaults_build_complete_state();
	test_strict_mode_rejects_unavailable_size();
	test_mode_selects_closest_refresh();
	test_strict_adaptive_sync_rejects_unsupported();
	return 0;
}
