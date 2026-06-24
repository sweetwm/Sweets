#include <cairo.h>
#include <pango/pangocairo.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>

#include "nag.h"

#define NAG_PAD 14   // logical edge padding
#define NAG_GAP 6    // logical spacing between text blocks
#define NAG_ACCENT 4 // logical width of the left accent stripe
#define NAG_DEFAULT_FONT "Monospace 10"
#define NAG_HINT_ALPHA 0.7 // hint text is the message color, dimmed

// A shm buffer that frees itself once the compositor releases it
struct nag_buffer {
	struct wl_buffer *wl_buffer;
	void *data;
	size_t size;
};

static void buffer_release(void *data, struct wl_buffer *wl_buffer) {
	struct nag_buffer *buffer = data;
	wl_buffer_destroy(buffer->wl_buffer);
	munmap(buffer->data, buffer->size);
	free(buffer);
}

static const struct wl_buffer_listener buffer_listener = {
	.release = buffer_release,
};

static struct nag_buffer *create_buffer(
	struct wl_shm *shm, int width, int height) {
	int stride = width * 4;
	size_t size = (size_t)stride * (size_t)height;

	int fd = memfd_create("sweets-nag", MFD_CLOEXEC);
	if (fd < 0) {
		return NULL;
	}
	if (ftruncate(fd, (off_t)size) < 0) {
		close(fd);
		return NULL;
	}
	void *data =
		mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (data == MAP_FAILED) {
		close(fd);
		return NULL;
	}

	struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, (int32_t)size);
	struct wl_buffer *wl_buffer = wl_shm_pool_create_buffer(
		pool, 0, width, height, stride, WL_SHM_FORMAT_ARGB8888);
	wl_shm_pool_destroy(pool);
	close(fd);

	struct nag_buffer *buffer = calloc(1, sizeof(*buffer));
	if (buffer == NULL) {
		wl_buffer_destroy(wl_buffer);
		munmap(data, size);
		return NULL;
	}
	buffer->wl_buffer = wl_buffer;
	buffer->data = data;
	buffer->size = size;
	wl_buffer_add_listener(wl_buffer, &buffer_listener, buffer);
	return buffer;
}

// Three stacked text blocks measured/drawn at the same coordinates
struct nag_text {
	PangoLayout *title;
	PangoLayout *message;
	PangoLayout *hint;
	int title_h;
	int message_h;
	int hint_h;
	int total_h;
};

static PangoLayout *make_layout(cairo_t *cairo,
	const PangoFontDescription *desc, int wrap, const char *text) {
	PangoLayout *layout = pango_cairo_create_layout(cairo);
	pango_layout_set_font_description(layout, desc); // copies desc
	pango_layout_set_width(layout, wrap);
	pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
	pango_layout_set_text(layout, text, -1);
	return layout;
}

static void text_build(cairo_t *cairo, struct sweets_nag *nag,
	int logical_width, struct nag_text *out) {
	int content_w = logical_width - 2 * NAG_PAD - NAG_ACCENT;
	if (content_w < 1) {
		content_w = 1;
	}
	int wrap = content_w * PANGO_SCALE;

	const char *font =
		nag->style.font != NULL ? nag->style.font : NAG_DEFAULT_FONT;
	PangoFontDescription *base = pango_font_description_from_string(font);
	PangoFontDescription *bold = pango_font_description_copy(base);
	pango_font_description_set_weight(bold, PANGO_WEIGHT_BOLD);

	out->title = make_layout(cairo, bold, wrap, nag->title);
	out->message = make_layout(cairo, base, wrap, nag->message);
	out->hint = make_layout(cairo, base, wrap, "Click the bar to dismiss");

	pango_font_description_free(bold);
	pango_font_description_free(base);

	pango_layout_get_pixel_size(out->title, NULL, &out->title_h);
	pango_layout_get_pixel_size(out->message, NULL, &out->message_h);
	pango_layout_get_pixel_size(out->hint, NULL, &out->hint_h);
	out->total_h = NAG_PAD + out->title_h + NAG_GAP + out->message_h +
		       NAG_GAP + out->hint_h + NAG_PAD;
}

static void text_free(struct nag_text *text) {
	g_object_unref(text->title);
	g_object_unref(text->message);
	g_object_unref(text->hint);
}

int sweets_nag_content_height(struct sweets_nag_bar *bar, int logical_width) {
	cairo_surface_t *probe =
		cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 1, 1);
	cairo_t *cairo = cairo_create(probe);
	struct nag_text text;
	text_build(cairo, bar->nag, logical_width, &text);
	int height = text.total_h;
	text_free(&text);
	cairo_destroy(cairo);
	cairo_surface_destroy(probe);
	return height;
}

bool sweets_nag_render(struct sweets_nag_bar *bar) {
	int scale = bar->scale > 0 ? bar->scale : 1;
	int buffer_w = bar->width * scale;
	int buffer_h = bar->height * scale;
	if (buffer_w < 1 || buffer_h < 1) {
		return false;
	}

	struct nag_buffer *buffer =
		create_buffer(bar->nag->shm, buffer_w, buffer_h);
	if (buffer == NULL) {
		return false;
	}

	cairo_surface_t *surface =
		cairo_image_surface_create_for_data(buffer->data,
			CAIRO_FORMAT_ARGB32, buffer_w, buffer_h, buffer_w * 4);
	cairo_t *cairo = cairo_create(surface);
	cairo_scale(cairo, scale, scale); // draw in logical coordinates

	const struct sweets_nag_style *st = &bar->nag->style;
	cairo_set_source_rgba(
		cairo, st->bg[0], st->bg[1], st->bg[2], st->bg[3]);
	cairo_paint(cairo);
	cairo_set_source_rgba(cairo, st->accent[0], st->accent[1],
		st->accent[2], st->accent[3]);
	cairo_rectangle(cairo, 0, 0, NAG_ACCENT, bar->height);
	cairo_fill(cairo);

	struct nag_text text;
	text_build(cairo, bar->nag, bar->width, &text);
	int x = NAG_PAD + NAG_ACCENT;
	int y = NAG_PAD;
	cairo_set_source_rgba(
		cairo, st->text[0], st->text[1], st->text[2], st->text[3]);
	cairo_move_to(cairo, x, y);
	pango_cairo_show_layout(cairo, text.title);
	y += text.title_h + NAG_GAP;
	cairo_move_to(cairo, x, y);
	pango_cairo_show_layout(cairo, text.message);
	y += text.message_h + NAG_GAP;
	cairo_set_source_rgba(cairo, st->text[0], st->text[1], st->text[2],
		st->text[3] * NAG_HINT_ALPHA);
	cairo_move_to(cairo, x, y);
	pango_cairo_show_layout(cairo, text.hint);
	text_free(&text);

	cairo_destroy(cairo);
	cairo_surface_destroy(surface);

	wl_surface_set_buffer_scale(bar->surface, scale);
	wl_surface_attach(bar->surface, buffer->wl_buffer, 0, 0);
	wl_surface_damage_buffer(bar->surface, 0, 0, buffer_w, buffer_h);
	wl_surface_commit(bar->surface);
	return true;
}
