#ifndef SWEETS_BORDER_H
#define SWEETS_BORDER_H

#include <stdbool.h>

#include <wlr/util/box.h>

struct sweets_view;
struct sweets_compositor;

const char *sweets_border_radius_unsupported_reason(
	const struct sweets_compositor *compositor, int radius);

void sweets_border_refresh_radius(struct sweets_compositor *compositor);

void sweets_border_refresh_capture(struct sweets_view *view);

int sweets_border_width(struct sweets_view *view);

bool sweets_border_create(struct sweets_view *view);

void sweets_border_set_content(
	struct sweets_view *view, int content_w, int content_h);

void sweets_border_content_size(struct sweets_view *view, int *w, int *h);

void sweets_border_clip(struct sweets_view *view, int content_w, int content_h,
	struct wlr_box vis);

void sweets_border_set_focused(struct sweets_view *view, bool focused);

// Fade the border in/out with the window-open animation (1.0 = fully opaque)
void sweets_border_set_opacity(struct sweets_view *view, float opacity);

#endif
