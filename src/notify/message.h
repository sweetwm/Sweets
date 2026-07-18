#ifndef SWEETS_NOTIFY_MESSAGE_H
#define SWEETS_NOTIFY_MESSAGE_H

#include <stdbool.h>
#include <stddef.h>

#define SWEETS_CONFIG_ERROR_DISPLAY_MAX ((size_t)64 * 1024)

char *sweets_config_error_display_copy(
	const char *message, size_t *len, bool *truncated);

#endif
