#include <assert.h>

#include "layout/geometry/columns.h"

// area: x=100 y=50 w=1000 h=600; outer=10 inner=8
static struct wlr_box area(void) {
	return (struct wlr_box){
		.x = 100, .y = 50, .width = 1000, .height = 600};
}

static struct wlr_box equal_slot(
	struct sweets_resolved_gaps gaps, int count, int index) {
	return sweets_columns_slot(area(), gaps, count, index, (double)index,
		1.0, (double)count, true, false);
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
	// last column reaches the right outer edge with no leftover
	assert(prev_right == 100 + 1000 - 10);
}

static void test_last_absorbs_remainder(void) {
	struct sweets_resolved_gaps gaps = {.inner = 0, .outer = 0};
	// width 1000 / 3 = 333 base, last takes the remainder
	assert(equal_slot(gaps, 3, 0).width == 333);
	assert(equal_slot(gaps, 3, 1).width == 333);
	assert(equal_slot(gaps, 3, 2).width == 334);
}

// A heavier column takes proportionally more width; gaps and edges hold
static void test_weighted_columns(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	// weights 1, 3 over two columns: avail = 1000-20-8 = 972
	double total = 4.0;
	struct wlr_box a = sweets_columns_slot(
		area(), gaps, 2, 0, 0.0, 1.0, total, true, false);
	struct wlr_box b = sweets_columns_slot(
		area(), gaps, 2, 1, 1.0, 3.0, total, true, false);
	assert(a.x == 110);
	assert(a.width == 972 / 4); // 243
	assert(b.x - (a.x + a.width) == 8);
	assert(b.x + b.width == 100 + 1000 - 10); // reaches right edge
	assert(b.width > a.width);
}

// Vertical rows: full width, stacked top to bottom, reaching the bottom edge
static void test_rows_orientation(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	int count = 3;
	int prev_bottom = 60; // top inner edge
	for (int i = 0; i < count; i++) {
		struct wlr_box b = sweets_columns_slot(area(), gaps, count, i,
			(double)i, 1.0, (double)count, false, false);
		assert(b.x == 110); // full width, aligned to outer gap
		assert(b.width == 1000 - 20);
		assert(b.height > 0);
		if (i == 0) {
			assert(b.y == 60);
		} else {
			assert(b.y - prev_bottom == 8); // one inner gap
		}
		prev_bottom = b.y + b.height;
	}
	assert(prev_bottom == 50 + 600 - 10); // reaches the bottom edge
}

// Reversed order: the first window (index 0) sits at the high edge
static void test_reversed_order(void) {
	struct sweets_resolved_gaps gaps = {.inner = 0, .outer = 0};
	// two equal columns, reversed: index 0 is the right half
	struct wlr_box first = sweets_columns_slot(
		area(), gaps, 2, 0, 0.0, 1.0, 2.0, true, true);
	struct wlr_box second = sweets_columns_slot(
		area(), gaps, 2, 1, 1.0, 1.0, 2.0, true, true);
	assert(first.x == 100 + 500); // right half
	assert(second.x == 100);      // left half
	assert(first.x + first.width == 100 + 1000);
}

static void test_out_of_range_is_empty(void) {
	struct sweets_resolved_gaps gaps = {.inner = 8, .outer = 10};
	struct wlr_box b = sweets_columns_slot(
		area(), gaps, 3, 5, 0.0, 1.0, 3.0, true, false);
	assert(b.width == 0 && b.height == 0);
	b = sweets_columns_slot(area(), gaps, 0, 0, 0.0, 1.0, 0.0, true, false);
	assert(b.width == 0 && b.height == 0);
}

int main(void) {
	test_single_column_fills_area();
	test_columns_tile_exactly();
	test_last_absorbs_remainder();
	test_weighted_columns();
	test_rows_orientation();
	test_reversed_order();
	test_out_of_range_is_empty();
	return 0;
}
