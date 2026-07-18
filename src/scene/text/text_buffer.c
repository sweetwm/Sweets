#include "scene/text/text_buffer.h"

#include <drm_fourcc.h>
#include <math.h>
#include <pango/pangocairo.h>
#include <stdlib.h>
#include <wlr/interfaces/wlr_buffer.h>
#include <wlr/types/wlr_scene.h>

// --- cairo buffer ---

struct sweets_cairo_buffer {
	struct wlr_buffer base;
	cairo_surface_t *surface;
};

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

static struct sweets_cairo_buffer *cairo_buffer_create(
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

// --- text buffer ---

#define TEXT_BUFFER_DEFAULT_FONT "Sans 10"

static PangoLayout *build_layout(
	cairo_t *cairo, const char *text, const char *font, int max_width) {
	PangoFontDescription *desc = pango_font_description_from_string(
		font != NULL ? font : TEXT_BUFFER_DEFAULT_FONT);
	PangoLayout *layout = pango_cairo_create_layout(cairo);
	pango_layout_set_font_description(layout, desc); // copies desc
	pango_font_description_free(desc);
	pango_layout_set_text(layout, text != NULL ? text : "", -1);
	pango_layout_set_width(layout, max_width * PANGO_SCALE);
	pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
	pango_layout_set_single_paragraph_mode(layout, true);
	return layout;
}

struct wlr_scene_buffer *sweets_text_buffer_create(
	struct wlr_scene_tree *parent, const char *text, const char *font,
	int box_width, int box_height, int pad_x, double scale,
	const float color[4]) {
	if (parent == NULL || box_width < 1 || box_height < 1) {
		return NULL;
	}

	struct sweets_cairo_buffer *cb =
		cairo_buffer_create(box_width, box_height, scale);
	if (cb == NULL) {
		return NULL;
	}

	cairo_t *cairo = cairo_create(cb->surface);
	cairo_set_antialias(cairo, CAIRO_ANTIALIAS_BEST);

	int text_width = box_width - 2 * pad_x;
	if (text_width < 1) {
		text_width = 1;
	}
	PangoLayout *layout = build_layout(cairo, text, font, text_width);

	int text_h = 0;
	pango_layout_get_pixel_size(layout, NULL, &text_h);
	double y = (box_height - text_h) / 2.0;
	if (y < 0) {
		y = 0;
	}

	cairo_set_source_rgba(cairo, color[0], color[1], color[2], color[3]);
	cairo_move_to(cairo, pad_x, y);
	pango_cairo_show_layout(cairo, layout);

	g_object_unref(layout);
	cairo_destroy(cairo);
	cairo_surface_flush(cb->surface);

	struct wlr_scene_buffer *scene_buffer =
		wlr_scene_buffer_create(parent, &cb->base);
	// The scene keeps its own ref; drop ours so the buffer frees with it
	wlr_buffer_drop(&cb->base);
	if (scene_buffer == NULL) {
		return NULL;
	}
	wlr_scene_buffer_set_dest_size(scene_buffer, box_width, box_height);
	return scene_buffer;
}
