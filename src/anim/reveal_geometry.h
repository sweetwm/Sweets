#ifndef SWEETS_ANIM_REVEAL_GEOMETRY_H
#define SWEETS_ANIM_REVEAL_GEOMETRY_H

#include <stdbool.h>
#include <wlr/util/box.h>

// Largest single rectangle in target that blocker does not cover
bool sweets_reveal_visible_box(
	struct wlr_box target, struct wlr_box blocker, struct wlr_box *visible);

#endif
