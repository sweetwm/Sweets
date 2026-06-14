#ifndef SWEETS_BORDER_H
#define SWEETS_BORDER_H

#include <stdbool.h>

struct sweets_view;

// Create the four border rects under the view's container scene tree
void sweets_border_create(struct sweets_view *view);

// Wrap a content area of content_w x content_h
void sweets_border_set_content(
	struct sweets_view *view, int content_w, int content_h);

// Recolor the border for the focused or unfocused state.
void sweets_border_set_focused(struct sweets_view *view, bool focused);

#endif
