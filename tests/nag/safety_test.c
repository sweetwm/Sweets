#include <assert.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "nag/input.h"
#include "nag/render_limits.h"
#include "notify/message.h"

static FILE *make_input(const void *data, size_t size) {
	FILE *file = tmpfile();
	assert(file != NULL);
	assert(fwrite(data, 1, size, file) == size);
	assert(fflush(file) == 0);
	assert(fseek(file, 0, SEEK_SET) == 0);
	return file;
}

static enum sweets_nag_input_result read_input(FILE *file, char **message) {
	int fd = fileno(file);
	assert(fd >= 0);
	return sweets_nag_read_message(fd, message);
}

static void test_input(void) {
	const char short_message[] = "broken config \n\t";
	FILE *file = make_input(short_message, sizeof(short_message) - 1);
	char *message = NULL;
	assert(read_input(file, &message) == SWEETS_NAG_INPUT_OK);
	assert(strcmp(message, "broken config") == 0);
	free(message);
	fclose(file);

	const char whitespace[] = " \r\n\t";
	file = make_input(whitespace, sizeof(whitespace) - 1);
	assert(read_input(file, &message) == SWEETS_NAG_INPUT_EMPTY);
	assert(message == NULL);
	fclose(file);

	const char binary[] = {'a', '\0', 'b'};
	file = make_input(binary, sizeof(binary));
	assert(read_input(file, &message) == SWEETS_NAG_INPUT_INVALID);
	assert(message == NULL);
	fclose(file);
}

static void test_input_limit(void) {
	char *data = malloc(SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1);
	assert(data != NULL);
	memset(data, 'x', SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1);

	FILE *file = make_input(data, SWEETS_CONFIG_ERROR_DISPLAY_MAX);
	char *message = NULL;
	assert(read_input(file, &message) == SWEETS_NAG_INPUT_OK);
	assert(strlen(message) == SWEETS_CONFIG_ERROR_DISPLAY_MAX);
	free(message);
	fclose(file);

	file = make_input(data, SWEETS_CONFIG_ERROR_DISPLAY_MAX + 1);
	assert(read_input(file, &message) == SWEETS_NAG_INPUT_TOO_LARGE);
	assert(message == NULL);
	fclose(file);
	free(data);
}

static void test_geometry(void) {
	struct sweets_nag_buffer_geometry geometry;
	assert(sweets_nag_buffer_geometry(1920, 100, 2, &geometry));
	assert(geometry.width == 3840);
	assert(geometry.height == 200);
	assert(geometry.stride == 15360);
	assert(geometry.size == 3072000);

	assert(!sweets_nag_buffer_geometry(0, 100, 1, &geometry));
	assert(!sweets_nag_buffer_geometry(
		1920, SWEETS_NAG_LOGICAL_HEIGHT_MAX + 1, 1, &geometry));
	assert(!sweets_nag_buffer_geometry(INT_MAX, 1, 2, &geometry));
	assert(!sweets_nag_buffer_geometry(INT32_MAX / 4 + 1, 1, 1, &geometry));

	assert(sweets_nag_buffer_geometry(
		4096, SWEETS_NAG_LOGICAL_HEIGHT_MAX, 2, &geometry));
	assert(geometry.size == SWEETS_NAG_BUFFER_MAX_BYTES);
	assert(!sweets_nag_buffer_geometry(
		4097, SWEETS_NAG_LOGICAL_HEIGHT_MAX, 2, &geometry));
}

static void test_text_limits(void) {
	int value;
	assert(sweets_nag_wrap_width(1920, 1024, &value));
	assert(value == (1920 - 2 * SWEETS_NAG_PAD - SWEETS_NAG_ACCENT) * 1024);
	assert(!sweets_nag_wrap_width(INT_MAX, 1024, &value));
	assert(!sweets_nag_wrap_width(100, 0, &value));

	assert(sweets_nag_limit_content_height(20, 100, 20, &value));
	assert(value == 180);
	assert(sweets_nag_limit_content_height(20, INT_MAX, 20, &value));
	assert(value == SWEETS_NAG_LOGICAL_HEIGHT_MAX);
	assert(!sweets_nag_limit_content_height(-1, 10, 10, &value));
}

int main(void) {
	test_input();
	test_input_limit();
	test_geometry();
	test_text_limits();
	return 0;
}
