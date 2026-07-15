#ifndef SWEETS_ANIM_REVEAL_GEOMETRY_H
#define SWEETS_ANIM_REVEAL_GEOMETRY_H

#include <stdbool.h>
#include <wlr/util/box.h>

// Add clearance around a blocker before calculating the reveal
struct wlr_box sweets_reveal_blocker_with_gap(struct wlr_box blocker, int gap);

// Largest single rectangle in target that blocker does not cover
bool sweets_reveal_visible_box(
	struct wlr_box target, struct wlr_box blocker, struct wlr_box *visible);

#endif
