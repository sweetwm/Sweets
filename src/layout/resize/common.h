#ifndef SWEETS_LAYOUT_RESIZE_COMMON_H
#define SWEETS_LAYOUT_RESIZE_COMMON_H

#include "layout/registry.h"

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

// The view's workspace when it is tiled, visible, and arranged by `layout`;
// NULL means the drag handler should decline
struct sweets_workspace *sweets_resize_workspace_for(
	struct sweets_view *view, enum sweets_layout_kind layout);

// Index of `view` among the tiled views of `ws` (-1 when not tiled there);
// always writes the tiled total to `count_out`
int sweets_resize_tiled_index(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, struct sweets_view *view, int *count_out);

// Clamp a master/split percentage to the shared 10-90 drag range
double sweets_resize_clamp_percent(double percent);

#endif
