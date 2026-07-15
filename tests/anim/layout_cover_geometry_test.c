#include <assert.h>

#include "anim/layout/cover_geometry.h"

static void test_single_blocker(void) {
	struct wlr_box regions[SWEETS_LAYOUT_COVER_REGIONS];
	sweets_layout_cover_regions((struct wlr_box){0, 0, 100, 100},
		(struct wlr_box){25, 20, 50, 60}, regions);
	assert(regions[0].x == 0 && regions[0].y == 0 &&
		regions[0].width == 100 && regions[0].height == 20);
	assert(regions[1].x == 0 && regions[1].y == 80 &&
		regions[1].width == 100 && regions[1].height == 20);
	assert(regions[2].x == 0 && regions[2].y == 20 &&
		regions[2].width == 25 && regions[2].height == 60);
	assert(regions[3].x == 75 && regions[3].y == 20 &&
		regions[3].width == 25 && regions[3].height == 60);

	int area = 0;
	for (int i = 0; i < SWEETS_LAYOUT_COVER_REGIONS; i++) {
		area += regions[i].width * regions[i].height;
	}
	assert(area == 100 * 100 - 50 * 60);
}

static void test_two_blockers(void) {
	struct wlr_box blockers[2] = {
		{10, 10, 30, 50},
		{60, 30, 30, 50},
	};
	struct wlr_box regions[SWEETS_LAYOUT_COVER_MAX_REGIONS];
	size_t count = sweets_layout_cover_regions_around(
		(struct wlr_box){0, 0, 100, 100}, blockers, 2, regions);
	assert(count > SWEETS_LAYOUT_COVER_REGIONS);

	int area = 0;
	for (size_t i = 0; i < count; i++) {
		area += regions[i].width * regions[i].height;
		for (size_t blocker = 0; blocker < 2; blocker++) {
			struct wlr_box intersection;
			assert(!wlr_box_intersection(&intersection, &regions[i],
				&blockers[blocker]));
		}
	}
	assert(area == 100 * 100 - 2 * 30 * 50);
}

int main(void) {
	test_single_blocker();
	test_two_blockers();
	return 0;
}
