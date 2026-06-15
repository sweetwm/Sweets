#include <assert.h>
#include <wlr/util/edges.h>

#include "layout/resize.h"

int main(void) {
	struct wlr_box start = {
		.x = 100, .y = 100, .width = 200, .height = 150};

	// Right/bottom edges grow with a positive delta; the origin is fixed.
	struct wlr_box se = sweets_resize_box(
		start, WLR_EDGE_RIGHT | WLR_EDGE_BOTTOM, 20, 10, 32);
	assert(se.x == 100 && se.y == 100);
	assert(se.width == 220 && se.height == 160);

	// Left/top edges move the origin and keep the opposite edge pinned.
	struct wlr_box nw = sweets_resize_box(
		start, WLR_EDGE_LEFT | WLR_EDGE_TOP, 30, 40, 32);
	assert(nw.x == 130 && nw.y == 140);
	assert(nw.width == 170 && nw.height == 110);
	assert(nw.x + nw.width == start.x + start.width);
	assert(nw.y + nw.height == start.y + start.height);

	// Dragging a left edge past the minimum clamps width and pins the
	// right edge in place.
	struct wlr_box clamp =
		sweets_resize_box(start, WLR_EDGE_LEFT, 1000, 0, 32);
	assert(clamp.width == 32);
	assert(clamp.x + clamp.width == start.x + start.width);

	return 0;
}
