#include "config/error.h"

#include <stdlib.h>
#include <string.h>

// Lua errors read "chunkname:line: message"; pull the line when chunkname is
// the known config path (file paths here carry no colon of their own)
static int parse_error_line(const char *message, const char *path) {
	if (message == NULL || path == NULL) {
		return 0;
	}
	size_t path_len = strlen(path);
	if (strncmp(message, path, path_len) != 0 || message[path_len] != ':') {
		return 0;
	}

	const char *p = message + path_len + 1;
	if (*p < '0' || *p > '9') {
		return 0;
	}
	int line = 0;
	while (*p >= '0' && *p <= '9') {
		line = line * 10 + (*p - '0');
		p++;
	}
	return *p == ':' ? line : 0;
}

void sweets_config_error_clear(struct sweets_config_error *error) {
	if (error == NULL) {
		return;
	}
	free(error->message);
	free(error->path);
	error->message = NULL;
	error->path = NULL;
	error->line = 0;
	error->set = false;
}

bool sweets_config_error_set(struct sweets_config_error *error,
	const char *path, const char *message) {
	if (error == NULL) {
		return true;
	}

	char *message_copy = message != NULL ? strdup(message) : NULL;
	char *path_copy = path != NULL ? strdup(path) : NULL;
	if ((message != NULL && message_copy == NULL) ||
		(path != NULL && path_copy == NULL)) {
		free(message_copy);
		free(path_copy);
		return false;
	}

	sweets_config_error_clear(error);
	error->message = message_copy;
	error->path = path_copy;
	error->line = parse_error_line(message, path);
	error->set = true;
	return true;
}
