#include "anim/workspace_slide_mask.h"

#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void mask_workspace(
	struct sweets_workspace *workspace, bool *bars_masked) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->scene_tree->node.enabled) {
			continue;
		}
		view->slide_masked = true;
		wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	}
	*bars_masked = workspace->group_bars_tree != NULL &&
		       workspace->group_bars_tree->node.enabled;
	if (*bars_masked) {
		wlr_scene_node_set_enabled(
			&workspace->group_bars_tree->node, false);
	}
}

static void restore_workspace(
	struct sweets_workspace *workspace, bool *bars_masked) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->slide_masked) {
			continue;
		}
		view->slide_masked = false;
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	}
	if (*bars_masked && workspace->group_bars_tree != NULL) {
		wlr_scene_node_set_enabled(
			&workspace->group_bars_tree->node, true);
	}
	*bars_masked = false;
}

void sweets_ws_slide_mask_begin(struct sweets_output *render_output) {
	struct sweets_output *owner;
	wl_list_for_each (owner, &render_output->compositor->outputs, link) {
		if (owner == render_output || !owner->ws_slide.active) {
			continue;
		}
		mask_workspace(&owner->workspaces[owner->ws_slide.out_index],
			&owner->ws_slide.out_bars_masked);
		mask_workspace(&owner->workspaces[owner->ws_slide.in_index],
			&owner->ws_slide.in_bars_masked);
	}
}

void sweets_ws_slide_mask_end(struct sweets_output *render_output) {
	struct sweets_output *owner;
	wl_list_for_each (owner, &render_output->compositor->outputs, link) {
		if (owner == render_output || !owner->ws_slide.active) {
			continue;
		}
		restore_workspace(&owner->workspaces[owner->ws_slide.out_index],
			&owner->ws_slide.out_bars_masked);
		restore_workspace(&owner->workspaces[owner->ws_slide.in_index],
			&owner->ws_slide.in_bars_masked);
	}
}
