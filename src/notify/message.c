#include "notify/message.h"

#include <stdlib.h>
#include <string.h>

#define SWEETS_TRUNCATION_SUFFIX "\n[config error truncated]\n"

char *sweets_config_error_display_copy(
	const char *message, size_t *len, bool *truncated) {
	if (len != NULL) {
		*len = 0;
	}
	if (truncated != NULL) {
		*truncated = false;
	}
	if (message == NULL) {
		return NULL;
	}

	size_t message_len =
		strnlen(message, SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1);
	if (message_len <= SWEETS_CONFIG_ERROR_DISPLAY_MAX) {
		char *copy = malloc(message_len + 1);
		if (copy == NULL) {
			return NULL;
		}
		memcpy(copy, message, message_len + 1);
		if (len != NULL) {
			*len = message_len;
		}
		return copy;
	}

	const size_t suffix_len = sizeof(SWEETS_TRUNCATION_SUFFIX) - 1;
	size_t prefix_len = SWEETS_CONFIG_ERROR_DISPLAY_MAX - suffix_len;
	while (prefix_len > 0 &&
		((unsigned char)message[prefix_len] & 0xC0U) == 0x80U) {
		prefix_len--;
	}
	char *copy = malloc(prefix_len + suffix_len + 1);
	if (copy == NULL) {
		return NULL;
	}
	memcpy(copy, message, prefix_len);
	memcpy(copy + prefix_len, SWEETS_TRUNCATION_SUFFIX, suffix_len + 1);
	if (len != NULL) {
		*len = prefix_len + suffix_len;
	}
	if (truncated != NULL) {
		*truncated = true;
	}
	return copy;
}
