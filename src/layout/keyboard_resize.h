#ifndef SWEETS_KEYBOARD_RESIZE_H
#define SWEETS_KEYBOARD_RESIZE_H

#include <stdbool.h>

struct sweets_compositor;

// Resize the focused normal tiled view along the requested layout axis
bool sweets_layout_resize_focused(
	struct sweets_compositor *compositor, bool vertical, bool grow);

#endif
