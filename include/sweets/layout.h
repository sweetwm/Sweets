#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

#include <stdint.h>

struct sweets_server;
struct sweets_view;

// Re-tile all non-floating views on every output
void sweets_layout_arrange(struct sweets_server *server);

// Current master-stack split percent for the view's output, or 0 if N/A. Used
// to anchor an interactive resize at grab start.
int sweets_layout_master_percent(struct sweets_view *view);

// Move the master/stack boundary by a horizontal drag of `dx` pixels from a
// split of `start_percent`, for an interactive resize of a tiled view. No-op
// unless the boundary-facing edge of a master/stack pair is grabbed. Floating
// views resize freely elsewhere.
void sweets_layout_resize_split(
	struct sweets_view *view, uint32_t edges, int start_percent, int dx);

// Flip a view between tiled and floating, then re-arrange
void sweets_view_toggle_floating(struct sweets_view *view);

#endif
