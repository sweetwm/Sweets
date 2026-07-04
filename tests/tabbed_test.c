#include <assert.h>

#include "layout/geometry/tabbed.h"

// area: x=100 y=50 w=1000 h=600; outer=10 inner=8 bar=24
static struct wlr_box area(void) {
	return (struct wlr_box){
		.x = 100, .y = 50, .width = 1000, .height = 600};
}

static void test_bar_box_reserves_top_strip(void) {
	struct wlr_box bar;
	assert(sweets_tabbed_bar_box(area(), 10, 8, 24, &bar));
	assert(bar.x == 110);
	assert(bar.y == 60);
	assert(bar.width == 980);
	assert(bar.height == 24);
}

static void test_content_sits_below_bar(void) {
	struct wlr_box slot = sweets_tabbed_content_slot(area(), 10, 8, 24);
	assert(slot.x == 110);
	// top = 50 + 10 + 24 + 8
	assert(slot.y == 92);
	assert(slot.width == 980);
	// height = 600 - 20 - 24 - 8
	assert(slot.height == 548);
}

static void test_no_room_drops_bar(void) {
	// A short area cannot fit the strip plus a window: no bar, full slot
	struct wlr_box tiny = {.x = 0, .y = 0, .width = 400, .height = 40};
	struct wlr_box bar;
	assert(!sweets_tabbed_bar_box(tiny, 10, 8, 24, &bar));
	struct wlr_box slot = sweets_tabbed_content_slot(tiny, 10, 8, 24);
	assert(slot.y == 10);
	assert(slot.height == 20);
}

static void test_zero_gaps(void) {
	struct wlr_box a = {.x = 0, .y = 0, .width = 800, .height = 600};
	struct wlr_box bar;
	assert(sweets_tabbed_bar_box(a, 0, 0, 30, &bar));
	assert(bar.x == 0 && bar.y == 0 && bar.width == 800 &&
		bar.height == 30);
	struct wlr_box slot = sweets_tabbed_content_slot(a, 0, 0, 30);
	assert(slot.y == 30);
	assert(slot.height == 570);
}

static void test_segment_index_maps_x_to_tab(void) {
	// bar x=110 w=980; 4 tabs -> seg_w=245
	struct wlr_box bar = {.x = 110, .y = 60, .width = 980, .height = 24};
	assert(sweets_tabbed_segment_index(bar, 4, 110) == 0);
	assert(sweets_tabbed_segment_index(bar, 4, 354) == 0); // 110+244
	assert(sweets_tabbed_segment_index(bar, 4, 355) == 1); // 110+245
	assert(sweets_tabbed_segment_index(bar, 4, 600) == 2);
	assert(sweets_tabbed_segment_index(bar, 4, 1089) ==
		3); // last px in bar
}

static void test_segment_index_last_absorbs_remainder(void) {
	// w=1000, 3 tabs -> seg_w=333, remainder 1px belongs to the last tab
	struct wlr_box bar = {.x = 0, .y = 0, .width = 1000, .height = 24};
	assert(sweets_tabbed_segment_index(bar, 3, 998) == 2);
	assert(sweets_tabbed_segment_index(bar, 3, 999) == 2);
	// A single tab always resolves to index 0
	assert(sweets_tabbed_segment_index(bar, 1, 500) == 0);
}

int main(void) {
	test_bar_box_reserves_top_strip();
	test_content_sits_below_bar();
	test_no_room_drops_bar();
	test_zero_gaps();
	test_segment_index_maps_x_to_tab();
	test_segment_index_last_absorbs_remainder();
	return 0;
}
