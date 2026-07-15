#include "anim/reveal_geometry.h"

#include <stddef.h>

struct wlr_box sweets_reveal_blocker_with_gap(struct wlr_box blocker, int gap) {
	if (gap <= 0) {
		return blocker;
	}
	return (struct wlr_box){
		.x = blocker.x - gap,
		.y = blocker.y - gap,
		.width = blocker.width + 2 * gap,
		.height = blocker.height + 2 * gap,
	};
}

static int64_t area(struct wlr_box box) {
	return (int64_t)box.width * box.height;
}

bool sweets_reveal_visible_box(struct wlr_box target, struct wlr_box blocker,
	struct wlr_box *visible) {
	struct wlr_box overlap;
	if (!wlr_box_intersection(&overlap, &target, &blocker)) {
		*visible = target;
		return true;
	}

	struct wlr_box candidates[4] = {
		{target.x, target.y, overlap.x - target.x, target.height},
		{overlap.x + overlap.width, target.y,
			target.x + target.width - overlap.x - overlap.width,
			target.height},
		{target.x, target.y, target.width, overlap.y - target.y},
		{target.x, overlap.y + overlap.height, target.width,
			target.y + target.height - overlap.y - overlap.height},
	};

	int best = -1;
	int64_t best_area = 0;
	for (int i = 0; i < 4; i++) {
		int64_t candidate_area = area(candidates[i]);
		if (candidate_area > best_area) {
			best = i;
			best_area = candidate_area;
		}
	}
	if (best < 0) {
		*visible = (struct wlr_box){0};
		return false;
	}
	*visible = candidates[best];
	return true;
}
