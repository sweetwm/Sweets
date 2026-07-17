#include "nag/input.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "notify/message.h"

static ssize_t read_retry(int fd, void *buffer, size_t size) {
	ssize_t result;
	do {
		result = read(fd, buffer, size);
	} while (result < 0 && errno == EINTR);
	return result;
}

enum sweets_nag_input_result sweets_nag_read_message(int fd, char **message) {
	if (message == NULL) {
		errno = EINVAL;
		return SWEETS_NAG_INPUT_ERROR;
	}
	*message = NULL;

	char *buffer = malloc(SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1);
	if (buffer == NULL) {
		return SWEETS_NAG_INPUT_ERROR;
	}

	size_t length = 0;
	while (length < SWEETS_CONFIG_ERROR_DISPLAY_MAX) {
		size_t remaining = SWEETS_CONFIG_ERROR_DISPLAY_MAX - length;
		ssize_t count = read_retry(fd, buffer + length, remaining);
		if (count < 0) {
			int saved_errno = errno;
			free(buffer);
			errno = saved_errno;
			return SWEETS_NAG_INPUT_ERROR;
		}
		if (count == 0) {
			break;
		}
		if ((size_t)count > remaining) {
			free(buffer);
			errno = EIO;
			return SWEETS_NAG_INPUT_ERROR;
		}
		length += (size_t)count;
	}

	if (length == SWEETS_CONFIG_ERROR_DISPLAY_MAX) {
		char extra;
		ssize_t count = read_retry(fd, &extra, 1);
		if (count < 0) {
			int saved_errno = errno;
			free(buffer);
			errno = saved_errno;
			return SWEETS_NAG_INPUT_ERROR;
		}
		if (count > 0) {
			free(buffer);
			errno = EFBIG;
			return SWEETS_NAG_INPUT_TOO_LARGE;
		}
	}

	if (length > SWEETS_CONFIG_ERROR_DISPLAY_MAX ||
		memchr(buffer, '\0', length) != NULL) {
		free(buffer);
		errno = EINVAL;
		return SWEETS_NAG_INPUT_INVALID;
	}
	while (length > 0 &&
		(buffer[length - 1] == '\n' || buffer[length - 1] == '\r' ||
			buffer[length - 1] == ' ' ||
			buffer[length - 1] == '\t')) {
		length--;
	}
	if (length == 0) {
		free(buffer);
		return SWEETS_NAG_INPUT_EMPTY;
	}

	buffer[length] = '\0';
	*message = buffer;
	return SWEETS_NAG_INPUT_OK;
}
