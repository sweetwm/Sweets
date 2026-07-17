#include <assert.h>
#include <stdbool.h>

#include "config/config.h"
#include "config/monitor_compare.h"

static struct sweets_monitor_config monitor_rule(char *name) {
	return (struct sweets_monitor_config){
		.name = name,
		.has_position = true,
		.x = 2560,
		.y = 0,
		.has_mode = true,
		.width = 2560,
		.height = 1440,
		.refresh_mhz = 144000,
		.has_scale = true,
		.scale = 1.25F,
		.has_transform = true,
		.transform = WL_OUTPUT_TRANSFORM_90,
		.has_enabled = true,
		.enabled = true,
		.has_adaptive_sync = true,
		.adaptive_sync = true,
	};
}

static void assert_configured_fields_are_compared(
	const struct sweets_config *left, struct sweets_config *right) {
	struct sweets_monitor_config original = right->monitors[0];

	right->monitors[0].x++;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
	right->monitors[0].refresh_mhz++;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
	right->monitors[0].scale = 1.5F;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
	right->monitors[0].transform = WL_OUTPUT_TRANSFORM_NORMAL;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
	right->monitors[0].enabled = false;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
	right->monitors[0].adaptive_sync = false;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
	right->monitors[0].has_adaptive_sync = false;
	assert(!sweets_monitor_rules_equal(left, right));
	right->monitors[0] = original;
}

static void assert_unconfigured_values_are_ignored(void) {
	char name[] = "DP-1";
	struct sweets_monitor_config left_rule = {.name = name};
	struct sweets_monitor_config right_rule = {
		.name = name,
		.x = 10,
		.y = 20,
		.width = 1,
		.height = 2,
		.refresh_mhz = 3,
		.scale = 2.0F,
		.transform = WL_OUTPUT_TRANSFORM_FLIPPED,
		.enabled = true,
		.adaptive_sync = true,
	};
	struct sweets_config left = {
		.monitors = &left_rule,
		.monitor_count = 1,
	};
	struct sweets_config right = {
		.monitors = &right_rule,
		.monitor_count = 1,
	};

	assert(sweets_monitor_rules_equal(&left, &right));
}

int main(void) {
	char first_name[] = "DP-1";
	char second_name[] = "DP-2";
	struct sweets_monitor_config left_rules[] = {
		monitor_rule(first_name),
		monitor_rule(second_name),
	};
	struct sweets_monitor_config right_rules[] = {
		monitor_rule(second_name),
		monitor_rule(first_name),
	};
	struct sweets_config left = {
		.monitors = left_rules,
		.monitor_count = 2,
	};
	struct sweets_config right = {
		.monitors = right_rules,
		.monitor_count = 2,
	};

	assert(sweets_monitor_rules_equal(&left, &left));
	assert(sweets_monitor_rules_equal(&left, &right));
	assert(!sweets_monitor_rules_equal(NULL, &right));
	right.monitor_count = 1;
	assert(!sweets_monitor_rules_equal(&left, &right));
	right.monitor_count = 2;
	assert_configured_fields_are_compared(&left, &right);
	right.monitors[0].name = first_name;
	assert(!sweets_monitor_rules_equal(&left, &right));

	assert_unconfigured_values_are_ignored();
	return 0;
}
