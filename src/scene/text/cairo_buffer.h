#ifndef SWEETS_SCENE_TEXT_CAIRO_BUFFER_H
#define SWEETS_SCENE_TEXT_CAIRO_BUFFER_H

#include <cairo.h>
#include <wlr/types/wlr_buffer.h>

struct sweets_cairo_buffer {
	struct wlr_buffer base;
	cairo_surface_t *surface;
};

struct sweets_cairo_buffer *sweets_cairo_buffer_create(
	int logical_width, int logical_height, double scale);

#endif
