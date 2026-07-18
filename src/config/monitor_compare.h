#ifndef SWEETS_CONFIG_MONITOR_COMPARE_H
#define SWEETS_CONFIG_MONITOR_COMPARE_H

#include <stdbool.h>

struct sweets_config;

bool sweets_monitor_rules_equal(
	const struct sweets_config *left, const struct sweets_config *right);

#endif
