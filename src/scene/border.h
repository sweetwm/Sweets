#ifndef SWEETS_BORDER_H
#define SWEETS_BORDER_H

#include <stdbool.h>

struct sweets_view;

int sweets_border_width(struct sweets_view *view);

void sweets_border_create(struct sweets_view *view);

void sweets_border_set_content(
	struct sweets_view *view, int content_w, int content_h);

void sweets_border_set_focused(struct sweets_view *view, bool focused);

#endif
