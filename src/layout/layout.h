#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

#include <stdint.h>
#include <wlr/util/box.h>

struct sweets_compositor;
struct sweets_config;
struct sweets_view;
struct sweets_output;

// Re-tile all non-floating views on every output
void sweets_layout_arrange(struct sweets_compositor *compositor);

// Master column width in px for `tiled_count` tiled views across `usable_width`
// Shared by the tiler and drag-drop so they agree on the master/stack split
int sweets_layout_master_width(const struct sweets_config *config,
	int usable_width, int tiled_count, double master_percent);

void sweets_layout_commit_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

void sweets_layout_stage_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

// Current master-stack split percent for the view's output
// Used to anchor interactive resize at grab start
double sweets_layout_master_percent(struct sweets_view *view);

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

// Adjust the master/stack split from a tiled resize drag
// No-op unless the grabbed edge faces the split
void sweets_layout_resize_split(
	struct sweets_view *view, uint32_t edges, double start_percent, int dx);

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dy);

// Finish an interactive move of a tiled view dropped at layout point (x, y)
// `origin` is the view's center at drag start, used to pick the reorder entry
// edge so the placement threshold is symmetric across travel directions
void sweets_layout_drop_view(struct sweets_view *view, double x, double y,
	double origin_x, double origin_y);

// Re-home a dropped floating view to the workspace under layout point (x, y),
// keeping its free position so toggling it tiled lands on the drop monitor
void sweets_layout_rehome_floating(
	struct sweets_view *view, double x, double y);

// Center a floating view on `output`, in that output's layout coords, and raise
void sweets_layout_center_floating(
	struct sweets_view *view, struct sweets_output *output);

void sweets_layout_center_floating_on(struct sweets_view *view,
	struct sweets_output *output, struct wlr_box anchor);

// Flip a view between tiled and floating, then re-arrange
void sweets_view_toggle_floating(struct sweets_view *view);

#endif
