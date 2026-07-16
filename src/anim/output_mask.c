#include "anim/output_mask.h"

#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void mask_view(struct sweets_view *view) {
	struct wlr_scene_tree *zoom = view->open_anim.zoom_snapshot;
	if (zoom != NULL) {
		wlr_scene_node_set_enabled(&zoom->node, false);
	}
	if (!view->scene_tree->node.enabled || view->anim_output_masked) {
		return;
	}
	view->anim_output_masked = true;
	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
}

static void restore_view(struct sweets_view *view) {
	struct wlr_scene_tree *zoom = view->open_anim.zoom_snapshot;
	if (zoom != NULL) {
		wlr_scene_node_set_enabled(&zoom->node, true);
	}
	if (!view->anim_output_masked) {
		return;
	}
	view->anim_output_masked = false;
	wlr_scene_node_set_enabled(&view->scene_tree->node, true);
}

static void mask_workspace(
	struct sweets_workspace *workspace, bool *bars_masked) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		mask_view(view);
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
		restore_view(view);
	}
	if (*bars_masked && workspace->group_bars_tree != NULL) {
		wlr_scene_node_set_enabled(
			&workspace->group_bars_tree->node, true);
	}
	*bars_masked = false;
}

static void mask_view_animations(struct sweets_output *owner) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		struct sweets_view *view;
		wl_list_for_each (view, &owner->workspaces[i].views, link) {
			if (view->move_anim.active ||
				view->open_anim.zoom_snapshot != NULL) {
				mask_view(view);
			}
		}
	}
}

static void restore_view_animations(struct sweets_output *owner) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		struct sweets_view *view;
		wl_list_for_each (view, &owner->workspaces[i].views, link) {
			restore_view(view);
		}
	}
}

void sweets_anim_output_mask_begin(struct sweets_output *render_output) {
	struct sweets_output *owner;
	wl_list_for_each (owner, &render_output->compositor->outputs, link) {
		if (owner == render_output) {
			continue;
		}
		if (owner->ws_slide.active) {
			mask_workspace(
				&owner->workspaces[owner->ws_slide.out_index],
				&owner->ws_slide.out_bars_masked);
			mask_workspace(
				&owner->workspaces[owner->ws_slide.in_index],
				&owner->ws_slide.in_bars_masked);
		}
		mask_view_animations(owner);
	}
}

void sweets_anim_output_mask_end(struct sweets_output *render_output) {
	struct sweets_output *owner;
	wl_list_for_each (owner, &render_output->compositor->outputs, link) {
		if (owner == render_output) {
			continue;
		}
		if (owner->ws_slide.active) {
			restore_workspace(
				&owner->workspaces[owner->ws_slide.out_index],
				&owner->ws_slide.out_bars_masked);
			restore_workspace(
				&owner->workspaces[owner->ws_slide.in_index],
				&owner->ws_slide.in_bars_masked);
		}
		restore_view_animations(owner);
	}
}
