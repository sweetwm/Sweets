#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

#include <stdint.h>

struct sweets_compositor;
struct sweets_view;

// Re-tile all non-floating views on every output
void sweets_layout_arrange(struct sweets_compositor *compositor);

void sweets_layout_commit_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

void sweets_layout_stage_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

// Current master-stack split percent for the view's output, or 0 if N/A. Used
// to anchor an interactive resize at grab start.
double sweets_layout_master_percent(struct sweets_view *view);

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

// Move the master/stack boundary by a horizontal drag of `dx` pixels from a
// split of `start_percent`, for an interactive resize of a tiled view. No-op
// unless the boundary-facing edge of a master/stack pair is grabbed. Floating
// views resize freely elsewhere.
void sweets_layout_resize_split(
	struct sweets_view *view, uint32_t edges, double start_percent, int dx);

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dy);

// Finish an interactive move of a tiled view dropped at layout point (x, y)
void sweets_layout_drop_view(struct sweets_view *view, double x, double y);

// Flip a view between tiled and floating, then re-arrange
void sweets_view_toggle_floating(struct sweets_view *view);

#endif
