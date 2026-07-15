#ifndef SWEETS_WORKSPACE_H
#define SWEETS_WORKSPACE_H

#include <stdbool.h>
#include <stdint.h>
#include <wayland-server-core.h>

#include "layout/registry.h"
#include "layout/transition.h"

// Workspaces 1..10, bound to MOD+1..9 and MOD+0
#define SWEETS_WORKSPACE_COUNT 10
#define SWEETS_DWINDLE_MAX_SPLITS 32
#define SWEETS_GRID_MAX_ROWS 16

struct sweets_compositor;
struct sweets_layout_cover;
struct sweets_mode_cover;
struct sweets_output;
struct sweets_view;
struct wlr_ext_workspace_handle_v1;
struct wlr_scene_tree;

struct sweets_workspace {
	struct sweets_output *output;
	struct wlr_ext_workspace_handle_v1 *ext_workspace;
	int index;
	struct wl_list views; // sweets_view.link
	bool special;
	bool visible;
	double master_percent;
	double dwindle_ratio[SWEETS_DWINDLE_MAX_SPLITS]; // split 1.. %, [0]
							 // unused
	double grid_row_weight[SWEETS_GRID_MAX_ROWS]; // grid row-height shares
	enum sweets_layout_kind layout;
	enum sweets_master_position master_position;
	struct sweets_layout_transition layout_transition;
	bool relayout_pending;
	bool layout_morph_reverse_pending;
	bool layout_cover_sync_pending;
	struct sweets_layout_cover *layout_cover;
	struct sweets_mode_cover *mode_cover;
	struct wlr_scene_tree *normal_tree;
	struct wlr_scene_tree *float_tree;
	struct wlr_scene_tree *group_bars_tree; // group tab strips, lazy
	uint64_t group_bars_sig; // hash of last-drawn tab strips, skip redraw
	bool group_bars_drawn;	 // strips currently built from group_bars_sig
	bool cursor_saved;
	double cursor_dx;
	double cursor_dy;
};

// Initialize an output's workspaces (all empty) and make the first one active
void sweets_workspace_init(struct sweets_output *output);

// Re-apply configured workspace owners after reload or output hotplug
void sweets_workspace_apply_config(struct sweets_compositor *compositor);

// Logical active output for keyboard-driven actions
struct sweets_output *sweets_output_current(
	struct sweets_compositor *compositor);

// Mark an output as active for keyboard-driven actions
void sweets_output_activate(
	struct sweets_compositor *compositor, struct sweets_output *output);

// Real pointer input makes the output under the cursor active
void sweets_output_activate_at_cursor(struct sweets_compositor *compositor);

// Place a freshly mapped view on `output`'s workspace `index`
void sweets_view_assign_workspace_on(struct sweets_compositor *compositor,
	struct sweets_view *view, struct sweets_output *output, int index);

// Show workspace `index` on `output`, hiding the previous one and moving focus
void sweets_workspace_switch(struct sweets_compositor *compositor,
	struct sweets_output *output, int index);

// Move `view` to workspace `index` on its own output
void sweets_workspace_move_view(struct sweets_compositor *compositor,
	struct sweets_view *view, int index);

bool sweets_workspace_is_visible(const struct sweets_workspace *workspace);

double sweets_workspace_master_percent(
	const struct sweets_workspace *workspace);
void sweets_workspace_set_master_percent(
	struct sweets_workspace *workspace, double percent);

double sweets_workspace_dwindle_ratio(
	const struct sweets_workspace *workspace, int split);
void sweets_workspace_set_dwindle_ratio(
	struct sweets_workspace *workspace, int split, double percent);

double sweets_workspace_grid_row_weight(
	const struct sweets_workspace *workspace, int row);
void sweets_workspace_set_grid_row_weight(
	struct sweets_workspace *workspace, int row, double weight);
struct wlr_scene_tree *sweets_workspace_normal_tree(
	struct sweets_workspace *workspace);
struct wlr_scene_tree *sweets_workspace_float_tree(
	struct sweets_workspace *workspace);
void sweets_workspace_reparent_view(struct sweets_view *view);
struct sweets_workspace *sweets_output_active_workspace(
	struct sweets_output *output);

#endif
