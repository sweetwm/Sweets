#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

#include <stdint.h>
#include <wlr/util/box.h>

struct sweets_compositor;
struct sweets_config;
struct sweets_view;
struct sweets_output;
struct sweets_workspace;

// Re-tile all non-floating views on every output
void sweets_layout_arrange(struct sweets_compositor *compositor);

void sweets_layout_arrange_workspace(struct sweets_compositor *compositor,
	struct sweets_output *output, struct sweets_workspace *workspace,
	bool commit_resize);

// Hide windows a maximized/fullscreen view covers (kept in step with its real
// geometry); also called from the commit path when a cover settles or shrinks
void sweets_layout_apply_occlusion(struct sweets_workspace *workspace);

int sweets_layout_master_width(const struct sweets_config *config,
	int usable_width, int tiled_count, double master_percent);

void sweets_layout_commit_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

void sweets_layout_stage_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

double sweets_layout_master_percent(struct sweets_view *view);

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_split(
	struct sweets_view *view, uint32_t edges, double start_percent, int dx);

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dy);

void sweets_layout_drop_view(struct sweets_view *view, double x, double y,
	double origin_x, double origin_y);

void sweets_layout_rehome_floating(
	struct sweets_view *view, double x, double y);

void sweets_layout_center_floating(
	struct sweets_view *view, struct sweets_output *output);

void sweets_layout_center_floating_on(struct sweets_view *view,
	struct sweets_output *output, struct wlr_box anchor);

// Open a floating view at a window-rule size: each dimension is pixels when > 1
// or a fraction of the output when <= 1. Centers and clamps to the output
void sweets_layout_apply_floating_rule_size(
	struct sweets_view *view, double w, double h);

void sweets_view_toggle_floating(struct sweets_view *view);

#endif
