#include "scene/text/cairo_buffer.h"

#include <drm_fourcc.h>
#include <math.h>
#include <stdlib.h>
#include <wlr/interfaces/wlr_buffer.h>

static struct sweets_cairo_buffer *cairo_buffer_from_buffer(
	struct wlr_buffer *buffer) {
	struct sweets_cairo_buffer *cb = wl_container_of(buffer, cb, base);
	return cb;
}

static void cairo_buffer_destroy(struct wlr_buffer *buffer) {
	struct sweets_cairo_buffer *cb = cairo_buffer_from_buffer(buffer);
	cairo_surface_destroy(cb->surface);
	free(cb);
}

static bool cairo_buffer_begin_data_ptr_access(struct wlr_buffer *buffer,
	uint32_t flags, void **data, uint32_t *format, size_t *stride) {
	(void)flags;
	struct sweets_cairo_buffer *cb = cairo_buffer_from_buffer(buffer);
	*data = cairo_image_surface_get_data(cb->surface);
	*format = DRM_FORMAT_ARGB8888;
	*stride = cairo_image_surface_get_stride(cb->surface);
	return *data != NULL;
}

static void cairo_buffer_end_data_ptr_access(struct wlr_buffer *buffer) {
	(void)buffer;
}

static const struct wlr_buffer_impl cairo_buffer_impl = {
	.destroy = cairo_buffer_destroy,
	.begin_data_ptr_access = cairo_buffer_begin_data_ptr_access,
	.end_data_ptr_access = cairo_buffer_end_data_ptr_access,
};

struct sweets_cairo_buffer *sweets_cairo_buffer_create(
	int logical_width, int logical_height, double scale) {
	if (logical_width < 1 || logical_height < 1 || scale <= 0.0) {
		return NULL;
	}
	int pixel_w = (int)lround(logical_width * scale);
	int pixel_h = (int)lround(logical_height * scale);

	cairo_surface_t *surface = cairo_image_surface_create(
		CAIRO_FORMAT_ARGB32, pixel_w, pixel_h);
	if (cairo_surface_status(surface) != CAIRO_STATUS_SUCCESS) {
		cairo_surface_destroy(surface);
		return NULL;
	}
	// Draw in logical coordinates; cairo/pango scale to the device surface
	cairo_surface_set_device_scale(surface, scale, scale);

	struct sweets_cairo_buffer *cb = calloc(1, sizeof(*cb));
	if (cb == NULL) {
		cairo_surface_destroy(surface);
		return NULL;
	}
	// The wlr_buffer reports pixel dimensions; the scene sets the dest size
	wlr_buffer_init(&cb->base, &cairo_buffer_impl, pixel_w, pixel_h);
	cb->surface = surface;
	return cb;
}
