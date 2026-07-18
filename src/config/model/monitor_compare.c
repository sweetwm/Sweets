#include "config/monitor_compare.h"

#include <string.h>

#include "config/config.h"

static const struct sweets_monitor_config *find_monitor(
	const struct sweets_config *config, const char *name) {
	for (size_t i = 0; i < config->monitor_count; i++) {
		if (config->monitors[i].name != NULL &&
			strcmp(config->monitors[i].name, name) == 0) {
			return &config->monitors[i];
		}
	}
	return NULL;
}

static bool monitor_equal(const struct sweets_monitor_config *left,
	const struct sweets_monitor_config *right) {
	if (left->has_position != right->has_position ||
		(left->has_position &&
			(left->x != right->x || left->y != right->y))) {
		return false;
	}
	if (left->has_mode != right->has_mode ||
		(left->has_mode &&
			(left->width != right->width ||
				left->height != right->height ||
				left->refresh_mhz != right->refresh_mhz))) {
		return false;
	}
	if (left->has_scale != right->has_scale ||
		(left->has_scale && left->scale != right->scale)) {
		return false;
	}
	if (left->has_transform != right->has_transform ||
		(left->has_transform && left->transform != right->transform)) {
		return false;
	}
	if (left->has_enabled != right->has_enabled ||
		(left->has_enabled && left->enabled != right->enabled)) {
		return false;
	}
	return left->has_adaptive_sync == right->has_adaptive_sync &&
	       (!left->has_adaptive_sync ||
		       left->adaptive_sync == right->adaptive_sync);
}

bool sweets_monitor_rules_equal(
	const struct sweets_config *left, const struct sweets_config *right) {
	if (left == right) {
		return true;
	}
	if (left == NULL || right == NULL ||
		left->monitor_count != right->monitor_count) {
		return false;
	}
	for (size_t i = 0; i < left->monitor_count; i++) {
		const struct sweets_monitor_config *monitor =
			&left->monitors[i];
		if (monitor->name == NULL) {
			return false;
		}
		const struct sweets_monitor_config *other =
			find_monitor(right, monitor->name);
		if (other == NULL || !monitor_equal(monitor, other)) {
			return false;
		}
	}
	return true;
}
