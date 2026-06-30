#include <assert.h>
#include <wlr/util/edges.h>

#include "layout/resize/resize.h"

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

	// centered-master split delta: master grows toward the dragged edge,
	// 2x so the edge tracks the cursor; stack windows drive the
	// master-facing edge only master right edge, 3 windows: symmetric grow
	// at 2x
	assert(sweets_resize_centered_delta(
		       true, false, 3, WLR_EDGE_RIGHT, 10) == 20);
	// master left edge, 3 windows: dragging left (dx<0) grows master
	assert(sweets_resize_centered_delta(
		       true, false, 3, WLR_EDGE_LEFT, -10) == 20);
	// count==2 is a plain master-left split: 1x gain, no left divider
	assert(sweets_resize_centered_delta(
		       true, true, 2, WLR_EDGE_RIGHT, 10) == 10);
	assert(sweets_resize_centered_delta(true, true, 2, WLR_EDGE_LEFT, 10) ==
		0);
	// right-column window: its left edge faces the master, drag left
	// shrinks
	assert(sweets_resize_centered_delta(
		       false, true, 3, WLR_EDGE_LEFT, -10) == -20);
	// left-column window: its right edge faces the master
	assert(sweets_resize_centered_delta(
		       false, false, 3, WLR_EDGE_RIGHT, 10) == -20);
	// edges that face the screen, not the master divider, do nothing
	assert(sweets_resize_centered_delta(
		       false, true, 3, WLR_EDGE_RIGHT, 10) == 0);
	assert(sweets_resize_centered_delta(
		       false, false, 3, WLR_EDGE_LEFT, 10) == 0);

	// centered-master vertical stack neighbor: +-2 in tiled order keeps the
	// same column (right column = idx 1,3,5; left column = idx 2,4)
	// 4 windows: right column has idx 1 and 3; left column only idx 2
	assert(sweets_resize_centered_stack_neighbor(1, 4, WLR_EDGE_BOTTOM) ==
		3);
	assert(sweets_resize_centered_stack_neighbor(3, 4, WLR_EDGE_TOP) == 1);
	// top of a column has no upper neighbor; bottom has no lower neighbor
	assert(sweets_resize_centered_stack_neighbor(1, 4, WLR_EDGE_TOP) == -1);
	assert(sweets_resize_centered_stack_neighbor(3, 4, WLR_EDGE_BOTTOM) ==
		-1);
	// idx 2 (left column) is alone until 5 windows: no neighbor at count 4
	assert(sweets_resize_centered_stack_neighbor(2, 4, WLR_EDGE_BOTTOM) ==
		-1);
	// 5 windows: left column gains idx 4 below idx 2
	assert(sweets_resize_centered_stack_neighbor(2, 5, WLR_EDGE_BOTTOM) ==
		4);
	assert(sweets_resize_centered_stack_neighbor(4, 5, WLR_EDGE_TOP) == 2);
	// master and horizontal edges never have a vertical stack neighbor
	assert(sweets_resize_centered_stack_neighbor(0, 5, WLR_EDGE_BOTTOM) ==
		-1);
	assert(sweets_resize_centered_stack_neighbor(1, 4, WLR_EDGE_LEFT) ==
		-1);
	// count<3 has no stacked columns at all
	assert(sweets_resize_centered_stack_neighbor(1, 2, WLR_EDGE_BOTTOM) ==
		-1);

	// dwindle drag targets: which split an edge of which window borders
	struct sweets_dwindle_targets t;
	// master pane right edge -> its own (split 0) vertical cut
	t = sweets_dwindle_drag_targets(0, 3, WLR_EDGE_RIGHT);
	assert(t.vertical == 0 && t.horizontal == -1);
	// window 1/2 left edge -> the master divider (split 0) too
	t = sweets_dwindle_drag_targets(1, 3, WLR_EDGE_LEFT);
	assert(t.vertical == 0);
	t = sweets_dwindle_drag_targets(2, 4, WLR_EDGE_LEFT);
	assert(t.vertical == 0);
	// window 1 bottom edge -> 2nd split (split 1)
	t = sweets_dwindle_drag_targets(1, 3, WLR_EDGE_BOTTOM);
	assert(t.horizontal == 1 && t.vertical == -1);
	// window 2/3 top edge -> that same 2nd split
	t = sweets_dwindle_drag_targets(2, 4, WLR_EDGE_TOP);
	assert(t.horizontal == 1);
	t = sweets_dwindle_drag_targets(3, 4, WLR_EDGE_TOP);
	assert(t.horizontal == 1);
	// the deep case the user wanted: window 2 right edge -> split 2, and
	// window 3 left edge is that same divider
	t = sweets_dwindle_drag_targets(2, 4, WLR_EDGE_RIGHT);
	assert(t.vertical == 2);
	t = sweets_dwindle_drag_targets(3, 4, WLR_EDGE_LEFT);
	assert(t.vertical == 2);
	// corner drag on the top-right window targets both axes at once
	t = sweets_dwindle_drag_targets(1, 3, WLR_EDGE_LEFT | WLR_EDGE_BOTTOM);
	assert(t.vertical == 0 && t.horizontal == 1);
	// last window's outer edges and a single window have no divider
	t = sweets_dwindle_drag_targets(1, 2, WLR_EDGE_BOTTOM);
	assert(t.horizontal == -1); // window 1 is last: its bottom is the edge
	t = sweets_dwindle_drag_targets(0, 1, WLR_EDGE_RIGHT);
	assert(t.vertical == -1 && t.horizontal == -1);

	// split span: replay the recursion to get the divisible dimension
	double ratios[4] = {50.0, 50.0, 50.0, 50.0};
	// split 0 spans the full width minus gaps: 1000 - 2*10 - 10 = 970
	assert(sweets_dwindle_split_span(1000, 800, 10, 10, ratios, 3, 0) ==
		970);
	// split 1 spans the full height: 800 - 2*10 - 10 = 770
	assert(sweets_dwindle_split_span(1000, 800, 10, 10, ratios, 3, 1) ==
		770);
	// split 2 sits inside the right column; split 0 shrinks its width first
	int s0 = sweets_dwindle_split_span(1000, 800, 10, 10, ratios, 4, 0);
	int cut0 = (int)(s0 * 50.0 / 100.0); // master takes half of 970 = 485
	int s2 = sweets_dwindle_split_span(1000, 800, 10, 10, ratios, 4, 2);
	assert(s2 == 970 - cut0 - 10); // remainder width minus the inner gap
	// out-of-range split yields no span
	assert(sweets_dwindle_split_span(1000, 800, 10, 10, ratios, 3, 5) == 0);

	// keyboard target: same split the focused window's pointer drag uses
	struct sweets_dwindle_kbd_target k;
	// master horizontal resize owns split 0, growing raises it
	k = sweets_dwindle_kbd_target(0, 4, false);
	assert(k.split == 0 && k.grow_raises);
	// window 1 horizontal: only its master divider, growing lowers split 0
	k = sweets_dwindle_kbd_target(1, 4, false);
	assert(k.split == 0 && !k.grow_raises);
	// the fix: window 2 horizontal owns split 2 (not master), grow raises
	// it
	k = sweets_dwindle_kbd_target(2, 4, false);
	assert(k.split == 2 && k.grow_raises);
	// window 3 horizontal is the far side of split 2, grow lowers it
	k = sweets_dwindle_kbd_target(3, 4, false);
	assert(k.split == 2 && !k.grow_raises);
	// window 1 vertical owns split 1 (2nd split), grow raises it
	k = sweets_dwindle_kbd_target(1, 4, true);
	assert(k.split == 1 && k.grow_raises);
	// window 2 vertical is the far side of split 1
	k = sweets_dwindle_kbd_target(2, 4, true);
	assert(k.split == 1 && !k.grow_raises);
	// deeper: window 4 vertical resize targets split 3, not split 1
	k = sweets_dwindle_kbd_target(4, 5, true);
	assert(k.split == 3 && !k.grow_raises);
	// master has no horizontal divider; single window has none either
	k = sweets_dwindle_kbd_target(0, 4, true);
	assert(k.split == -1);
	k = sweets_dwindle_kbd_target(0, 1, false);
	assert(k.split == -1);

	return 0;
}
