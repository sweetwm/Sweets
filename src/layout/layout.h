#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

#include <stdbool.h>

#include "layout/registry.h"

struct sweets_compositor;
struct sweets_config;
struct sweets_view;
struct sweets_output;
struct sweets_workspace;

struct sweets_workspace *sweets_layout_active_target(
	struct sweets_compositor *compositor);

// Re-tile all non-floating views on every output
void sweets_layout_arrange(struct sweets_compositor *compositor);

void sweets_layout_arrange_workspace(struct sweets_compositor *compositor,
	struct sweets_output *output, struct sweets_workspace *workspace);

int sweets_layout_master_extent(const struct sweets_config *config,
	int usable_span, int tiled_count, double master_percent);

// True when view is the only tiled window on its workspace (smart borders)
bool sweets_layout_view_is_sole_tiled(struct sweets_view *view);

void sweets_layout_commit_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

void sweets_layout_stage_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h);

void sweets_layout_set_kind(
	struct sweets_compositor *compositor, enum sweets_layout_kind kind);

void sweets_layout_cycle_kind(struct sweets_compositor *compositor, int dir);

void sweets_layout_transition_poll(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

void sweets_layout_set_master_position(struct sweets_compositor *compositor,
	enum sweets_master_position position);

void sweets_layout_cycle_master_position(struct sweets_compositor *compositor);

void sweets_layout_grid_balance(struct sweets_compositor *compositor);

#endif
