#include <assert.h>

#include "layout/geometry/columns.h"

// area: x=100 y=50 w=1000 h=600; outer=10 inner=8
static struct wlr_box area(void) {
	return (struct wlr_box){
		.x = 100, .y = 50, .width = 1000, .height = 600};
}

static struct wlr_box equal_slot(
	struct sweets_resolved_gaps gaps, int count, int index) {
	return sweets_columns_slot(
		area(), gaps, count, index, (double)index, 1.0, (double)count);
}

static void test_single_column_fills_area(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	struct wlr_box b = equal_slot(gaps, 1, 0);
	assert(b.x == 110);
	assert(b.y == 60);
	assert(b.width == 1000 - 20);
	assert(b.height == 600 - 20);
}

static void test_columns_tile_exactly(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	int count = 4;
	int prev_right = 110; // left inner edge of the tiling region
	for (int i = 0; i < count; i++) {
		struct wlr_box b = equal_slot(gaps, count, i);
		// full height, aligned to the outer gap
		assert(b.y == 60);
		assert(b.height == 580);
		assert(b.width > 0);
		if (i == 0) {
			assert(b.x == 110);
		} else {
			// exactly one inner gap between adjacent columns
			assert(b.x - prev_right == 8);
		}
		prev_right = b.x + b.width;
	}
	assert(prev_right == 100 + 1000 - 10);
}

static void test_last_absorbs_remainder(void) {
	struct sweets_resolved_gaps gaps = {.inner = 0, .outer = 0};
	assert(equal_slot(gaps, 3, 0).width == 333);
	assert(equal_slot(gaps, 3, 1).width == 333);
	assert(equal_slot(gaps, 3, 2).width == 334);
}

static void test_weighted_columns(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	double total = 4.0;
	struct wlr_box a =
		sweets_columns_slot(area(), gaps, 2, 0, 0.0, 1.0, total);
	struct wlr_box b =
		sweets_columns_slot(area(), gaps, 2, 1, 1.0, 3.0, total);
	assert(a.x == 110);
	assert(a.width == 972 / 4); // 243
	assert(b.x - (a.x + a.width) == 8);
	assert(b.x + b.width == 100 + 1000 - 10); // reaches right edge
	assert(b.width > a.width);
}

static void test_out_of_range_is_empty(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	struct wlr_box b =
		sweets_columns_slot(area(), gaps, 3, 5, 0.0, 1.0, 3.0);
	assert(b.width == 0 && b.height == 0);
	b = sweets_columns_slot(area(), gaps, 0, 0, 0.0, 1.0, 0.0);
	assert(b.width == 0 && b.height == 0);
}

int main(void) {
	test_single_column_fills_area();
	test_columns_tile_exactly();
	test_last_absorbs_remainder();
	test_weighted_columns();
	test_out_of_range_is_empty();
	return 0;
}
