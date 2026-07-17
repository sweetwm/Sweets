#include <cairo.h>
#include <pango/pangocairo.h>

#include "nag/buffer.h"
#include "nag/nag.h"
#include "nag/render_limits.h"

#define NAG_DEFAULT_FONT "Monospace 10"
#define NAG_HINT_ALPHA 0.7

struct nag_text {
	PangoLayout *title;
	PangoLayout *message;
	PangoLayout *hint;
	int title_h;
	int message_h;
	int hint_h;
	int total_h;
};

static void text_free(struct nag_text *text) {
	if (text->title != NULL) {
		g_object_unref(text->title);
	}
	if (text->message != NULL) {
		g_object_unref(text->message);
	}
	if (text->hint != NULL) {
		g_object_unref(text->hint);
	}
	*text = (struct nag_text){0};
}

static PangoLayout *make_layout(cairo_t *cairo,
	const PangoFontDescription *description, int wrap, const char *text) {
	PangoLayout *layout = pango_cairo_create_layout(cairo);
	if (layout == NULL) {
		return NULL;
	}
	pango_layout_set_font_description(layout, description);
	pango_layout_set_width(layout, wrap);
	pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
	pango_layout_set_text(layout, text, -1);
	return layout;
}

static bool make_fonts(struct sweets_nag *nag, PangoFontDescription **base,
	PangoFontDescription **bold) {
	const char *font =
		nag->style.font != NULL ? nag->style.font : NAG_DEFAULT_FONT;
	*base = pango_font_description_from_string(font);
	if (*base == NULL) {
		return false;
	}
	*bold = pango_font_description_copy(*base);
	if (*bold == NULL) {
		pango_font_description_free(*base);
		*base = NULL;
		return false;
	}
	pango_font_description_set_weight(*bold, PANGO_WEIGHT_BOLD);
	return true;
}

static bool text_build(cairo_t *cairo, struct sweets_nag *nag,
	int logical_width, struct nag_text *out) {
	*out = (struct nag_text){0};
	int wrap;
	if (cairo_status(cairo) != CAIRO_STATUS_SUCCESS ||
		!sweets_nag_wrap_width(logical_width, PANGO_SCALE, &wrap)) {
		return false;
	}

	PangoFontDescription *base;
	PangoFontDescription *bold;
	if (!make_fonts(nag, &base, &bold)) {
		return false;
	}

	out->title = make_layout(cairo, bold, wrap, nag->title);
	out->hint = make_layout(cairo, base, wrap, "Click the bar to dismiss");
	pango_font_description_free(bold);
	if (out->title == NULL || out->hint == NULL) {
		pango_font_description_free(base);
		text_free(out);
		return false;
	}
	pango_layout_get_pixel_size(out->title, NULL, &out->title_h);
	pango_layout_get_pixel_size(out->hint, NULL, &out->hint_h);

	int fixed_height;
	if (!sweets_nag_limit_content_height(
		    out->title_h, 0, out->hint_h, &fixed_height) ||
		fixed_height >= SWEETS_NAG_LOGICAL_HEIGHT_MAX) {
		pango_font_description_free(base);
		text_free(out);
		return false;
	}
	out->message = make_layout(cairo, base, wrap, nag->message);
	pango_font_description_free(base);
	if (out->message == NULL) {
		text_free(out);
		return false;
	}
	int message_max = SWEETS_NAG_LOGICAL_HEIGHT_MAX - fixed_height;
	pango_layout_set_height(out->message, message_max * PANGO_SCALE);
	pango_layout_set_ellipsize(out->message, PANGO_ELLIPSIZE_END);
	pango_layout_get_pixel_size(out->message, NULL, &out->message_h);
	if (!sweets_nag_limit_content_height(
		    out->title_h, out->message_h, out->hint_h, &out->total_h)) {
		text_free(out);
		return false;
	}
	return true;
}

bool sweets_nag_content_height(
	struct sweets_nag_bar *bar, int logical_width, int *height) {
	if (bar == NULL || height == NULL) {
		return false;
	}
	cairo_surface_t *probe =
		cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 1, 1);
	if (cairo_surface_status(probe) != CAIRO_STATUS_SUCCESS) {
		cairo_surface_destroy(probe);
		return false;
	}
	cairo_t *cairo = cairo_create(probe);
	if (cairo_status(cairo) != CAIRO_STATUS_SUCCESS) {
		cairo_destroy(cairo);
		cairo_surface_destroy(probe);
		return false;
	}
	struct nag_text text;
	bool success = text_build(cairo, bar->nag, logical_width, &text);
	if (success) {
		*height = text.total_h;
		text_free(&text);
	}
	cairo_destroy(cairo);
	cairo_surface_destroy(probe);
	return success;
}

static bool draw_buffer(struct sweets_nag_bar *bar,
	const struct sweets_nag_buffer_geometry *geometry,
	struct sweets_nag_buffer *buffer) {
	cairo_surface_t *surface = cairo_image_surface_create_for_data(
		sweets_nag_buffer_data(buffer), CAIRO_FORMAT_ARGB32,
		geometry->width, geometry->height, geometry->stride);
	if (cairo_surface_status(surface) != CAIRO_STATUS_SUCCESS) {
		cairo_surface_destroy(surface);
		return false;
	}
	cairo_t *cairo = cairo_create(surface);
	if (cairo_status(cairo) != CAIRO_STATUS_SUCCESS) {
		cairo_destroy(cairo);
		cairo_surface_destroy(surface);
		return false;
	}
	cairo_scale(cairo, bar->scale, bar->scale);

	const struct sweets_nag_style *style = &bar->nag->style;
	cairo_set_source_rgba(
		cairo, style->bg[0], style->bg[1], style->bg[2], style->bg[3]);
	cairo_paint(cairo);
	cairo_set_source_rgba(cairo, style->accent[0], style->accent[1],
		style->accent[2], style->accent[3]);
	cairo_rectangle(cairo, 0, 0, SWEETS_NAG_ACCENT, bar->height);
	cairo_fill(cairo);

	struct nag_text text;
	if (!text_build(cairo, bar->nag, bar->width, &text)) {
		cairo_destroy(cairo);
		cairo_surface_destroy(surface);
		return false;
	}
	int x = SWEETS_NAG_PAD + SWEETS_NAG_ACCENT;
	int y = SWEETS_NAG_PAD;
	cairo_set_source_rgba(cairo, style->text[0], style->text[1],
		style->text[2], style->text[3]);
	cairo_move_to(cairo, x, y);
	pango_cairo_show_layout(cairo, text.title);
	y += text.title_h + SWEETS_NAG_GAP;
	cairo_move_to(cairo, x, y);
	pango_cairo_show_layout(cairo, text.message);
	y += text.message_h + SWEETS_NAG_GAP;
	cairo_set_source_rgba(cairo, style->text[0], style->text[1],
		style->text[2], style->text[3] * NAG_HINT_ALPHA);
	cairo_move_to(cairo, x, y);
	pango_cairo_show_layout(cairo, text.hint);
	text_free(&text);

	cairo_surface_flush(surface);
	bool success = cairo_status(cairo) == CAIRO_STATUS_SUCCESS &&
		       cairo_surface_status(surface) == CAIRO_STATUS_SUCCESS;
	cairo_destroy(cairo);
	cairo_surface_destroy(surface);
	return success;
}

bool sweets_nag_render(struct sweets_nag_bar *bar) {
	if (bar == NULL) {
		return false;
	}
	struct sweets_nag_buffer_geometry geometry;
	if (!sweets_nag_buffer_geometry(
		    bar->width, bar->height, bar->scale, &geometry)) {
		return false;
	}
	struct sweets_nag_buffer *buffer =
		sweets_nag_buffer_create(bar->nag, &geometry);
	if (buffer == NULL) {
		return false;
	}
	if (!draw_buffer(bar, &geometry, buffer)) {
		sweets_nag_buffer_discard(buffer);
		return false;
	}

	wl_surface_set_buffer_scale(bar->surface, bar->scale);
	wl_surface_attach(bar->surface, sweets_nag_buffer_wl(buffer), 0, 0);
	wl_surface_damage_buffer(
		bar->surface, 0, 0, geometry.width, geometry.height);
	wl_surface_commit(bar->surface);
	return true;
}
