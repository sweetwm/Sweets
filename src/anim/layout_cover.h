#ifndef SWEETS_ANIM_LAYOUT_COVER_H
#define SWEETS_ANIM_LAYOUT_COVER_H

#include <stdbool.h>
#include <wlr/util/box.h>

#include "layout/registry.h"

struct sweets_workspace;
struct sweets_view;

#define SWEETS_LAYOUT_COVER_REGIONS 4

// Classify Grid windows that stay below the moving Monocle winner
bool sweets_layout_cover_prepare(struct sweets_workspace *workspace,
	enum sweets_layout_kind from, enum sweets_layout_kind to);

// Classify final Grid slots after their transaction targets are staged
bool sweets_layout_cover_prepare_staged(struct sweets_workspace *workspace);

// Keep a Grid loser in its source slot during the visible cover
bool sweets_layout_cover_holds_geometry(const struct sweets_view *view);

// Finish the cover and allow a hidden Monocle size synchronization
bool sweets_layout_cover_take_hidden_sync(struct sweets_workspace *workspace);

// Capture final Grid slots after their transaction has applied
void sweets_layout_cover_capture_staged(struct sweets_workspace *workspace);

// Crop the frozen Grid around the moving winner
void sweets_layout_cover_update(
	struct sweets_workspace *workspace, struct sweets_view *winner);

// Release frozen cover pixels and restore final Grid nodes when needed
void sweets_layout_cover_finish(struct sweets_workspace *workspace);

// Keep cover-owned live views out of normal occlusion updates
bool sweets_layout_cover_owns_view(const struct sweets_view *view);

// Split bounds into four non-overlapping rectangles outside blocker
void sweets_layout_cover_regions(struct wlr_box bounds, struct wlr_box blocker,
	struct wlr_box regions[SWEETS_LAYOUT_COVER_REGIONS]);

#endif
