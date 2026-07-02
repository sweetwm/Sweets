#include <assert.h>

#include "layout/geometry/columns.h"

// area: x=100 y=50 w=1000 h=600; outer=10 inner=8
static struct wlr_box area(void) {
	return (struct wlr_box){
		.x = 100, .y = 50, .width = 1000, .height = 600};
}

static void test_single_column_fills_area(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	struct wlr_box b = sweets_columns_slot(area(), gaps, 1, 0);
	assert(b.x == 110);
	assert(b.y == 60);
	assert(b.width == 1000 - 20);
	assert(b.height == 600 - 20);
}

static void test_columns_tile_exactly(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	int count = 4;
	int prev_right = 110; // left inner edge of the tiling region
	int inner_total = 0;
	for (int i = 0; i < count; i++) {
		struct wlr_box b = sweets_columns_slot(area(), gaps, count, i);
		// full height, aligned to the outer gap
		assert(b.y == 60);
		assert(b.height == 580);
		assert(b.width > 0);
		if (i == 0) {
			assert(b.x == 110);
		} else {
			// exactly one inner gap between adjacent columns
			assert(b.x - prev_right == 8);
			inner_total += 8;
		}
		prev_right = b.x + b.width;
	}
	// last column reaches the right outer edge with no leftover
	assert(prev_right == 100 + 1000 - 10);
	assert(inner_total == 8 * (count - 1));
}

static void test_last_absorbs_remainder(void) {
	struct sweets_resolved_gaps gaps = {.inner = 0, .outer = 0};
	// width 1000 / 3 = 333 base, last takes 334
	struct wlr_box a = {.x = 0, .y = 0, .width = 1000, .height = 100};
	assert(sweets_columns_slot(a, gaps, 3, 0).width == 333);
	assert(sweets_columns_slot(a, gaps, 3, 1).width == 333);
	assert(sweets_columns_slot(a, gaps, 3, 2).width == 334);
}

static void test_out_of_range_is_empty(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	struct wlr_box b = sweets_columns_slot(area(), gaps, 3, 5);
	assert(b.width == 0 && b.height == 0);
	b = sweets_columns_slot(area(), gaps, 0, 0);
	assert(b.width == 0 && b.height == 0);
}

int main(void) {
	test_single_column_fills_area();
	test_columns_tile_exactly();
	test_last_absorbs_remainder();
	test_out_of_range_is_empty();
	return 0;
}
