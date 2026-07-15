#ifndef SWEETS_ANIM_LAYOUT_COVER_GEOMETRY_H
#define SWEETS_ANIM_LAYOUT_COVER_GEOMETRY_H

#include <stddef.h>
#include <wlr/util/box.h>

#define SWEETS_LAYOUT_COVER_SURVIVORS 2
#define SWEETS_LAYOUT_COVER_REGIONS 4
#define SWEETS_LAYOUT_COVER_MAX_REGIONS 16

// Split bounds into non-overlapping rectangles outside the blockers
size_t sweets_layout_cover_regions_around(struct wlr_box bounds,
	const struct wlr_box *blockers, size_t blocker_count,
	struct wlr_box regions[SWEETS_LAYOUT_COVER_MAX_REGIONS]);

// Split bounds into four rectangles outside one blocker
void sweets_layout_cover_regions(struct wlr_box bounds, struct wlr_box blocker,
	struct wlr_box regions[SWEETS_LAYOUT_COVER_REGIONS]);

#endif
