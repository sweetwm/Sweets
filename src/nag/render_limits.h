#ifndef SWEETS_NAG_RENDER_LIMITS_H
#define SWEETS_NAG_RENDER_LIMITS_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define SWEETS_NAG_PAD 14
#define SWEETS_NAG_GAP 6
#define SWEETS_NAG_ACCENT 4
#define SWEETS_NAG_LOGICAL_HEIGHT_MAX 1024
#define SWEETS_NAG_BUFFER_MAX_BYTES ((size_t)64 * 1024 * 1024)

struct sweets_nag_buffer_geometry {
	int32_t width;
	int32_t height;
	int32_t stride;
	size_t size;
};

bool sweets_nag_buffer_geometry(int logical_width, int logical_height,
	int scale, struct sweets_nag_buffer_geometry *geometry);
bool sweets_nag_wrap_width(
	int logical_width, int units_per_pixel, int *wrap_width);
bool sweets_nag_limit_content_height(
	int title, int message, int hint, int *height);

#endif
