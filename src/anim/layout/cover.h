#ifndef SWEETS_ANIM_LAYOUT_COVER_H
#define SWEETS_ANIM_LAYOUT_COVER_H

#include "anim/layout/cover_geometry.h"
#include "layout/registry.h"
#include <stdbool.h>

struct sweets_workspace;
struct sweets_view;

// Classify source windows that stay below the live target survivors
bool sweets_layout_cover_prepare(struct sweets_workspace *workspace,
	enum sweets_layout_kind from, enum sweets_layout_kind to);

// Classify final tiled slots after their transaction targets are staged
bool sweets_layout_cover_prepare_staged(struct sweets_workspace *workspace);

// Keep a covered loser in its source slot during the visible cover
bool sweets_layout_cover_holds_geometry(const struct sweets_view *view);

// Finish the cover and allow hidden target-size synchronization
bool sweets_layout_cover_take_hidden_sync(struct sweets_workspace *workspace);

// Capture final tiled slots after their transaction has applied
void sweets_layout_cover_capture_staged(struct sweets_workspace *workspace);

// Crop the frozen source layout around the moving survivors
void sweets_layout_cover_update(
	struct sweets_workspace *workspace, struct sweets_view *winner);

// Abort a cover before a referenced view leaves its workspace
void sweets_layout_cover_forget_view(struct sweets_view *view);

// Release a cover once every live survivor has settled
void sweets_layout_cover_maybe_finish(struct sweets_workspace *workspace);

// Release frozen cover pixels and restore final tiled nodes when needed
void sweets_layout_cover_finish(struct sweets_workspace *workspace);

// Keep cover-owned live views out of normal occlusion updates
bool sweets_layout_cover_owns_view(const struct sweets_view *view);

#endif
