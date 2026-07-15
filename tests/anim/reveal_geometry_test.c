#include <assert.h>

#include "anim/reveal_geometry.h"

static void assert_box(
	struct wlr_box box, int x, int y, int width, int height) {
	assert(box.x == x);
	assert(box.y == y);
	assert(box.width == width);
	assert(box.height == height);
}

static void test_no_overlap_keeps_target(void) {
	struct wlr_box visible;
	assert(sweets_reveal_visible_box((struct wlr_box){0, 0, 100, 80},
		(struct wlr_box){120, 0, 40, 80}, &visible));
	assert_box(visible, 0, 0, 100, 80);
}

static void test_full_cover_hides_target(void) {
	struct wlr_box visible;
	assert(!sweets_reveal_visible_box((struct wlr_box){50, 10, 100, 80},
		(struct wlr_box){0, 0, 200, 100}, &visible));
}

static void test_retreating_left_blocker_reveals_right(void) {
	struct wlr_box visible;
	struct wlr_box blocker = sweets_reveal_blocker_with_gap(
		(struct wlr_box){0, 0, 160, 80}, 8);
	assert(sweets_reveal_visible_box(
		(struct wlr_box){100, 0, 100, 80}, blocker, &visible));
	assert_box(visible, 168, 0, 32, 80);
}

static void test_growing_left_blocker_crops_closing_right(void) {
	struct wlr_box visible;
	struct wlr_box blocker = sweets_reveal_blocker_with_gap(
		(struct wlr_box){0, 0, 175, 80}, 8);
	assert(sweets_reveal_visible_box(
		(struct wlr_box){100, 0, 100, 80}, blocker, &visible));
	assert_box(visible, 183, 0, 17, 80);
}

static void test_bottom_blocker_reveals_top(void) {
	struct wlr_box visible;
	struct wlr_box blocker = sweets_reveal_blocker_with_gap(
		(struct wlr_box){0, 60, 100, 100}, 8);
	assert(sweets_reveal_visible_box(
		(struct wlr_box){0, 0, 100, 100}, blocker, &visible));
	assert_box(visible, 0, 0, 100, 52);
}

static void test_final_gap_keeps_full_target(void) {
	struct wlr_box visible;
	struct wlr_box blocker = sweets_reveal_blocker_with_gap(
		(struct wlr_box){0, 0, 160, 80}, 8);
	assert(sweets_reveal_visible_box(
		(struct wlr_box){168, 0, 32, 80}, blocker, &visible));
	assert_box(visible, 168, 0, 32, 80);
}

int main(void) {
	test_no_overlap_keeps_target();
	test_full_cover_hides_target();
	test_retreating_left_blocker_reveals_right();
	test_growing_left_blocker_crops_closing_right();
	test_bottom_blocker_reveals_top();
	test_final_gap_keeps_full_target();
	return 0;
}
