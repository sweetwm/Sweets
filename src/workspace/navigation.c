#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>

#include "anim/workspace_slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "ipc/event.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/placement/floating.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/display_mode.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"
#include "workspace/workspace_internal.h"

// Remember the pointer's offset within the focused view before leaving it
static void save_cursor(struct sweets_compositor *compositor) {
	struct sweets_view *focused = sweets_view_focused(compositor);
	if (focused == NULL || focused->workspace == NULL) {
		return;
	}
	struct sweets_workspace *workspace = focused->workspace;
	double dx;
	double dy;
	workspace->cursor_saved =
		sweets_cursor_view_offset(compositor->seat, focused, &dx, &dy);
	if (workspace->cursor_saved) {
		workspace->cursor_dx = dx;
		workspace->cursor_dy = dy;
	}
}

// Restore the saved pointer position, else center on the MRU view, then focus
static void focus_switched(struct sweets_compositor *compositor,
	struct sweets_output *output, int index) {
	struct sweets_workspace *workspace = &output->workspaces[index];
	struct sweets_view *target = sweets_view_workspace_mru(workspace, NULL);
	if (compositor->config->pointer_follow_workspace) {
		if (target != NULL && workspace->cursor_saved) {
			sweets_cursor_warp_to_view_offset(compositor->seat,
				target, workspace->cursor_dx,
				workspace->cursor_dy);
		} else if (target != NULL) {
			sweets_cursor_warp_to_view_center(
				compositor->seat, target);
		} else {
			sweets_cursor_warp_to_output_center(
				compositor->seat, output);
		}
	}
	sweets_ws_focus(compositor, workspace);
}

// dwm-style: switch the given output to its own copy of the workspace
static void switch_per_monitor(struct sweets_compositor *compositor,
	struct sweets_output *output, int index) {
	struct sweets_output *owner = sweets_ws_owner_output(compositor, index);
	if (owner != NULL) {
		output = owner;
	}
	sweets_output_activate(compositor, output);
	if (index != output->active_workspace) {
		int old_index = output->active_workspace;
		sweets_ws_show(compositor, output, index);
		sweets_layout_arrange(compositor);
		sweets_ws_slide_begin(output, old_index, index);
	}
	focus_switched(compositor, output, index);
}

static void switch_shared(struct sweets_compositor *compositor,
	struct sweets_output *current, int index) {
	struct sweets_output *visible =
		sweets_ws_output_showing(compositor, index);
	if (visible != NULL) {
		sweets_output_activate(compositor, visible);
		focus_switched(compositor, visible, index);
		return;
	}
	struct sweets_output *owner = sweets_ws_owner_output(compositor, index);
	struct sweets_output *holder =
		sweets_ws_output_holding(compositor, index);
	struct sweets_output *target =
		owner != NULL ? owner : (holder != NULL ? holder : current);
	if (holder != NULL && holder != target) {
		sweets_ws_migrate_views(compositor, holder, target, index);
	}
	int old_index = target->active_workspace;
	sweets_ws_show(compositor, target, index);
	sweets_layout_arrange(compositor);
	sweets_ws_slide_begin(target, old_index, index);
	sweets_output_activate(compositor, target);
	focus_switched(compositor, target, index);
}

void sweets_workspace_switch(struct sweets_compositor *compositor,
	struct sweets_output *output, int index) {
	if (output == NULL || index < 0 ||
		index >= compositor->config->workspace_limit) {
		return;
	}
	sweets_trace_focus("workspace_switch output=%s index=%d active=%d",
		output->wlr_output->name, index, output->active_workspace);
	save_cursor(compositor);
	if (compositor->config->workspace_mode == SWEETS_WORKSPACE_SHARED) {
		switch_shared(compositor, output, index);
	} else {
		switch_per_monitor(compositor, output, index);
	}
	sweets_ipc_emit_workspace(compositor, output);
}

// Output that should host workspace `index` when a window is moved onto it
static struct sweets_output *move_target_output(
	struct sweets_compositor *compositor, struct sweets_output *source,
	int index) {
	if (compositor->config->workspace_mode == SWEETS_WORKSPACE_SHARED) {
		struct sweets_output *home =
			sweets_ws_output_holding(compositor, index);
		if (home == NULL) {
			home = sweets_ws_output_showing(compositor, index);
		}
		if (home == NULL) {
			home = sweets_ws_owner_output(compositor, index);
		}
		return home != NULL ? home : source;
	}
	struct sweets_output *owner = sweets_ws_owner_output(compositor, index);
	return owner != NULL ? owner : source;
}

void sweets_workspace_move_view(struct sweets_compositor *compositor,
	struct sweets_view *view, int index) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	if (index < 0 || index >= compositor->config->workspace_limit) {
		return;
	}
	struct sweets_output *source_output = view->workspace->output;
	struct sweets_output *output =
		move_target_output(compositor, source_output, index);
	struct sweets_workspace *target = &output->workspaces[index];
	if (view->workspace == target) {
		return;
	}
	sweets_ws_slide_prepare_mutation(source_output);
	sweets_ws_slide_prepare_mutation(output);
	sweets_resize_grab_abort(compositor);

	bool was_active =
		view->workspace ==
		&source_output->workspaces[source_output->active_workspace];
	bool now_active = index == output->active_workspace;
	if (now_active) {
		sweets_layout_defer_departure(view, view->workspace);
	}
	// A group is workspace-local; leaving the workspace leaves the group
	sweets_group_remove(view);
	wl_list_remove(&view->link);
	view->workspace = target;
	wl_list_insert(&target->views, &view->link);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	wlr_scene_node_set_enabled(&view->scene_tree->node, now_active);

	struct sweets_view *keep_focus =
		sweets_view_workspace_admit(target, view);

	if (view->floating && output != source_output) {
		sweets_layout_center_floating(view, output);
	}

	sweets_layout_arrange(compositor);

	if (compositor->config->workspace_move_follow) {
		sweets_workspace_switch(compositor, output, index);
		if (keep_focus == NULL) {
			sweets_view_focus(view);
			if (compositor->config->pointer_follow_workspace) {
				sweets_cursor_warp_to_view_center(
					compositor->seat, view);
			}
		}
		return;
	}

	if (was_active && (output != source_output || !now_active)) {
		sweets_ws_focus(compositor,
			&source_output
				->workspaces[source_output->active_workspace]);
	}
}
