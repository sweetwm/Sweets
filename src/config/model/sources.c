#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/model/internal.h"

static bool allocation_allowed(bool (*allowed)(void *data), void *data) {
	return allowed == NULL || allowed(data);
}

bool sweets_config_add_source_checked(struct sweets_config *config,
	const char *path, bool (*allowed)(void *data), void *data) {
	for (size_t i = 0; i < config->source_count; i++) {
		if (strcmp(config->sources[i], path) == 0) {
			return true;
		}
	}
	if (config->source_count == config->source_capacity) {
		if (!allocation_allowed(allowed, data)) {
			return false;
		}
		size_t cap = config->source_capacity
				     ? config->source_capacity * 2
				     : 4;
		char **grown = (char **)realloc(
			(void *)config->sources, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->sources = grown;
		config->source_capacity = cap;
	}
	if (!allocation_allowed(allowed, data)) {
		return false;
	}
	char *copy = strdup(path);
	if (copy == NULL) {
		return false;
	}
	config->sources[config->source_count++] = copy;
	return true;
}

bool sweets_config_add_source(struct sweets_config *config, const char *path) {
	return sweets_config_add_source_checked(config, path, NULL, NULL);
}
