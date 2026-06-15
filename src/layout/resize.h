#ifndef SWEETS_RESIZE_H
#define SWEETS_RESIZE_H

#include <stdint.h>
#include <wlr/util/box.h>

// Compute a new window box for an interactive resize
struct wlr_box sweets_resize_box(
	struct wlr_box start, uint32_t edges, int dx, int dy, int min);

#endif
