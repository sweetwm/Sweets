#ifndef SWEETS_CONFIG_ERROR_H
#define SWEETS_CONFIG_ERROR_H

#include <stdbool.h>

struct sweets_config_error {
	bool set;      // an error is currently recorded
	char *message; // owned failure text, NULL when unset
	char *path;    // owned config file path, NULL when not file-specific
	int line;      // 1-based source line, 0 when unknown
};

bool sweets_config_error_set(struct sweets_config_error *error,
	const char *path, const char *message);

void sweets_config_error_clear(struct sweets_config_error *error);

#endif
