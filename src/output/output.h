#ifndef SWEETS_OUTPUT_H
#define SWEETS_OUTPUT_H

#include <stdbool.h>
#include <stdint.h>
#include <wayland-server-core.h>
#include <wlr/util/box.h>

#include "anim/workspace/slide.h"
#include "diagnostics/output_commit.h"
#include "workspace/workspace.h"

struct sweets_compositor;
struct wlr_ext_workspace_group_handle_v1;
struct wlr_output;

// Connected output with per-workspace state
struct sweets_output {
	struct wl_list link; // sweets_compositor.outputs
	struct sweets_compositor *compositor;
	struct wlr_output *wlr_output;
	struct wlr_scene_output *scene_output;

	struct sweets_workspace workspaces[SWEETS_WORKSPACE_COUNT];
	struct wlr_ext_workspace_group_handle_v1 *ext_workspace_group;
	int active_workspace;
	double master_percent; // master-column width %, adjustable by resize
	double dwindle_ratio[SWEETS_DWINDLE_MAX_SPLITS]; // dwindle split 1.. %
	double grid_row_weight[SWEETS_GRID_MAX_ROWS]; // grid row-height shares

	struct sweets_ws_slide ws_slide; // workspace-switch slide animation

	struct wl_list layer_surfaces; // sweets_layer_surface.link
	struct wlr_box usable_area;    // full box minus exclusive layer zones
	struct sweets_output_commit_diagnostics commit_diagnostics;

	struct wl_listener frame;
	struct wl_listener request_state;
	struct wl_listener destroy;
};

// Initialize the output list and start listening for new outputs
void sweets_output_init(struct sweets_compositor *compositor);

// Apply current monitor config to all connected outputs
void sweets_output_apply_config(struct sweets_compositor *compositor);

// Re-commit one output's configured state; returns whether the commit took
bool sweets_output_reconfigure(
	struct sweets_compositor *compositor, struct sweets_output *output);

void sweets_output_refresh_layout(struct sweets_compositor *compositor);

struct sweets_output *sweets_output_from_wlr(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output);

// Find a connected output by connector name; NULL name matches nothing
struct sweets_output *sweets_output_by_name(
	struct sweets_compositor *compositor, const char *name);

bool sweets_output_set_enabled(struct sweets_compositor *compositor,
	struct sweets_output *output, bool enabled);

void sweets_output_schedule_frame(struct sweets_output *output);

#endif
