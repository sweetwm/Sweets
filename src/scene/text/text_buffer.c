#include "scene/text/text_buffer.h"

#include <pango/pangocairo.h>
#include <wlr/types/wlr_scene.h>

#include "scene/text/cairo_buffer.h"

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
		sweets_cairo_buffer_create(box_width, box_height, scale);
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
