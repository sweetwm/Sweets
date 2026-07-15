#include "anim/layout/cover_geometry.h"

#include <string.h>

static size_t subtract_blocker(
	struct wlr_box region, struct wlr_box blocker, struct wlr_box out[4]) {
	struct wlr_box cut;
	if (!wlr_box_intersection(&cut, &region, &blocker)) {
		out[0] = region;
		return 1;
	}

	struct wlr_box pieces[4] = {
		{region.x, region.y, region.width, cut.y - region.y},
		{region.x, cut.y + cut.height, region.width,
			region.y + region.height - cut.y - cut.height},
		{region.x, cut.y, cut.x - region.x, cut.height},
		{cut.x + cut.width, cut.y,
			region.x + region.width - cut.x - cut.width,
			cut.height},
	};
	size_t count = 0;
	for (size_t i = 0; i < 4; i++) {
		if (pieces[i].width > 0 && pieces[i].height > 0) {
			out[count++] = pieces[i];
		}
	}
	return count;
}

size_t sweets_layout_cover_regions_around(struct wlr_box bounds,
	const struct wlr_box *blockers, size_t blocker_count,
	struct wlr_box regions[SWEETS_LAYOUT_COVER_MAX_REGIONS]) {
	memset(regions, 0, SWEETS_LAYOUT_COVER_MAX_REGIONS * sizeof(*regions));
	regions[0] = bounds;
	size_t count = 1;
	if (blockers == NULL) {
		return count;
	}
	if (blocker_count > SWEETS_LAYOUT_COVER_SURVIVORS) {
		blocker_count = SWEETS_LAYOUT_COVER_SURVIVORS;
	}

	for (size_t blocker = 0; blocker < blocker_count; blocker++) {
		struct wlr_box next[SWEETS_LAYOUT_COVER_MAX_REGIONS] = {0};
		size_t next_count = 0;
		for (size_t i = 0; i < count; i++) {
			struct wlr_box pieces[4] = {0};
			size_t piece_count = subtract_blocker(
				regions[i], blockers[blocker], pieces);
			for (size_t piece = 0; piece < piece_count; piece++) {
				if (next_count >=
					SWEETS_LAYOUT_COVER_MAX_REGIONS) {
					break;
				}
				next[next_count++] = pieces[piece];
			}
		}
		memcpy(regions, next, sizeof(next));
		count = next_count;
	}
	return count;
}

void sweets_layout_cover_regions(struct wlr_box bounds, struct wlr_box blocker,
	struct wlr_box regions[SWEETS_LAYOUT_COVER_REGIONS]) {
	struct wlr_box all[SWEETS_LAYOUT_COVER_MAX_REGIONS];
	sweets_layout_cover_regions_around(bounds, &blocker, 1, all);
	memcpy(regions, all, SWEETS_LAYOUT_COVER_REGIONS * sizeof(*regions));
}
