#include <assert.h>
#include <wlr/util/edges.h>

#include "layout/resize.h"

int main(void) {
	struct wlr_box start = {
		.x = 100, .y = 100, .width = 200, .height = 150};

	struct wlr_box se = sweets_resize_box(
		start, WLR_EDGE_RIGHT | WLR_EDGE_BOTTOM, 20, 10, 32);
	assert(se.x == 100 && se.y == 100);
	assert(se.width == 220 && se.height == 160);

	struct wlr_box nw = sweets_resize_box(
		start, WLR_EDGE_LEFT | WLR_EDGE_TOP, 30, 40, 32);
	assert(nw.x == 130 && nw.y == 140);
	assert(nw.width == 170 && nw.height == 110);
	assert(nw.x + nw.width == start.x + start.width);
	assert(nw.y + nw.height == start.y + start.height);

	struct wlr_box clamp =
		sweets_resize_box(start, WLR_EDGE_LEFT, 1000, 0, 32);
	assert(clamp.width == 32);
	assert(clamp.x + clamp.width == start.x + start.width);

	assert(sweets_resize_master_percent(50.0, true, true) == 55.0);
	assert(sweets_resize_master_percent(50.0, false, true) == 45.0);
	assert(sweets_resize_master_percent(10.0, false, true) == 10.0);
	assert(sweets_resize_master_percent(90.0, true, true) == 90.0);

	double self = 1.0;
	double neighbor = 1.0;
	assert(sweets_resize_stack_pair(&self, &neighbor, true));
	assert(self == 1.1 && neighbor == 0.9);
	assert(sweets_resize_stack_pair(&self, &neighbor, false));
	assert(self == 1.0 && neighbor == 1.0);
	neighbor = 0.1;
	assert(!sweets_resize_stack_pair(&self, &neighbor, true));

	assert(sweets_resize_split_delta(true, true, 10, 3) == 10);   // left
	assert(sweets_resize_split_delta(true, false, 10, 3) == -10); // right
	assert(sweets_resize_split_delta(false, true, 10, 3) == 3);   // top
	assert(sweets_resize_split_delta(false, false, 10, 3) == -3); // bottom

	assert(sweets_resize_stack_delta(true, 10, 3) == 10);
	assert(sweets_resize_stack_delta(false, 10, 3) == 3);

	return 0;
}
