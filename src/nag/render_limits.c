#include "nag/render_limits.h"

#include <limits.h>
#include <string.h>

bool sweets_nag_buffer_geometry(int logical_width, int logical_height,
	int scale, struct sweets_nag_buffer_geometry *geometry) {
	if (geometry == NULL) {
		return false;
	}
	memset(geometry, 0, sizeof(*geometry));
	if (logical_width <= 0 || logical_height <= 0 || scale <= 0 ||
		logical_height > SWEETS_NAG_LOGICAL_HEIGHT_MAX) {
		return false;
	}
	if (logical_width > INT32_MAX / scale ||
		logical_height > INT32_MAX / scale) {
		return false;
	}

	int32_t width = logical_width * scale;
	int32_t height = logical_height * scale;
	if (width > INT32_MAX / 4) {
		return false;
	}
	int32_t stride = width * 4;
	if ((size_t)height > SIZE_MAX / (size_t)stride) {
		return false;
	}
	size_t size = (size_t)stride * (size_t)height;
	if (size > INT32_MAX || size > SWEETS_NAG_BUFFER_MAX_BYTES) {
		return false;
	}

	geometry->width = width;
	geometry->height = height;
	geometry->stride = stride;
	geometry->size = size;
	return true;
}

bool sweets_nag_wrap_width(
	int logical_width, int units_per_pixel, int *wrap_width) {
	if (logical_width <= 0 || units_per_pixel <= 0 || wrap_width == NULL) {
		return false;
	}
	int content = logical_width - 2 * SWEETS_NAG_PAD - SWEETS_NAG_ACCENT;
	if (content < 1) {
		content = 1;
	}
	if (content > INT_MAX / units_per_pixel) {
		return false;
	}
	*wrap_width = content * units_per_pixel;
	return true;
}

bool sweets_nag_limit_content_height(
	int title, int message, int hint, int *height) {
	if (title < 0 || message < 0 || hint < 0 || height == NULL) {
		return false;
	}
	size_t total = 2 * SWEETS_NAG_PAD + 2 * SWEETS_NAG_GAP;
	const int blocks[] = {title, message, hint};
	for (size_t i = 0; i < sizeof(blocks) / sizeof(blocks[0]); i++) {
		if ((size_t)blocks[i] > SWEETS_NAG_LOGICAL_HEIGHT_MAX - total) {
			*height = SWEETS_NAG_LOGICAL_HEIGHT_MAX;
			return true;
		}
		total += (size_t)blocks[i];
	}
	*height = (int)total;
	return true;
}
