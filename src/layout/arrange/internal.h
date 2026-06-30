#ifndef SWEETS_LAYOUT_ARRANGE_INTERNAL_H
#define SWEETS_LAYOUT_ARRANGE_INTERNAL_H

#include <stdbool.h>
#include <wlr/util/box.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_workspace;
struct sweets_view;

// Shared inputs handed to each layout's arrange function
struct sweets_arrange_ctx {
	struct sweets_compositor *compositor;
	struct sweets_output *output;
	struct sweets_workspace *workspace;
	struct wlr_box area; // usable area to tile within
};

// Apply a border-inclusive target box to a tiled view
void sweets_arrange_apply_geometry(struct sweets_compositor *compositor,
	struct sweets_view *view, struct wlr_box geo);

// Whether a view is excluded from tiling (floating, minimized, dragged, ...)
bool sweets_arrange_view_skips_tiling(
	struct sweets_compositor *compositor, struct sweets_view *view);

#endif
