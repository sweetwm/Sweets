#include <wlr/types/wlr_scene.h>

#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"
#include "workspace/workspace_internal.h"

void sweets_ws_migrate_views(struct sweets_compositor *compositor,
	struct sweets_output *src, struct sweets_output *dst, int index) {
	struct sweets_view *view, *tmp;
	sweets_resize_grab_abort(compositor);
	sweets_ws_slide_abort(src);
	sweets_ws_slide_abort(dst);
	wl_list_for_each_safe (view, tmp, &src->workspaces[index].views, link) {
		wl_list_remove(&view->link);
		view->workspace = &dst->workspaces[index];
		wl_list_insert(&dst->workspaces[index].views, &view->link);
		sweets_foreign_toplevel_update_outputs(view);
		sweets_foreign_toplevel_update_state(view);
		wlr_scene_node_set_enabled(&view->scene_tree->node,
			index == dst->active_workspace && !view->minimized);
	}
}

static void migrate_workspace_to_owner(
	struct sweets_compositor *compositor, int index) {
	struct sweets_output *owner = sweets_ws_owner_output(compositor, index);
	if (owner == NULL) {
		return;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output != owner) {
			sweets_ws_migrate_views(
				compositor, output, owner, index);
		}
	}
}

// In shared mode no two outputs may show the same workspace; move collisions to
// a free workspace so every monitor stays on a distinct one
static void dedup_shared_workspaces(struct sweets_compositor *compositor) {
	bool taken[SWEETS_WORKSPACE_COUNT] = {false};
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (!taken[output->active_workspace]) {
			taken[output->active_workspace] = true;
			continue;
		}
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			if (taken[i]) {
				continue;
			}
			struct sweets_output *owner =
				sweets_ws_owner_output(compositor, i);
			if (owner != NULL && owner != output) {
				continue;
			}
			sweets_ws_show(compositor, output, i);
			taken[i] = true;
			break;
		}
	}
}

static void evacuate_disabled_workspaces(struct sweets_compositor *compositor) {
	int limit = compositor->config->workspace_limit;
	if (limit >= SWEETS_WORKSPACE_COUNT) {
		return;
	}
	int target_index = limit - 1;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct sweets_workspace *target =
			&output->workspaces[target_index];
		for (int i = limit; i < SWEETS_WORKSPACE_COUNT; i++) {
			struct sweets_view *view, *tmp;
			wl_list_for_each_safe (
				view, tmp, &output->workspaces[i].views, link) {
				wl_list_remove(&view->link);
				view->workspace = target;
				wl_list_insert(&target->views, &view->link);
				sweets_workspace_reparent_view(view);
				sweets_foreign_toplevel_update_outputs(view);
				sweets_foreign_toplevel_update_state(view);
				wlr_scene_node_set_enabled(
					&view->scene_tree->node,
					target_index == output->active_workspace &&
						!view->minimized);
			}
		}
		if (output->active_workspace >= limit) {
			sweets_ws_show(compositor, output, target_index);
		}
	}
}

void sweets_workspace_apply_config(struct sweets_compositor *compositor) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		migrate_workspace_to_owner(compositor, i);
	}

	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		int first_owned = sweets_ws_first_owned(output);

		struct sweets_output *active_owner = sweets_ws_owner_output(
			compositor, output->active_workspace);
		bool active_owned_by_other =
			active_owner != NULL && active_owner != output;
		if (first_owned >= 0 && active_owned_by_other) {
			sweets_ws_show(compositor, output, first_owned);
		} else if (first_owned < 0 && active_owned_by_other) {
			sweets_ws_show(compositor, output,
				sweets_ws_first_unowned(compositor));
		}
	}
	if (compositor->config->workspace_mode == SWEETS_WORKSPACE_SHARED) {
		dedup_shared_workspaces(compositor);
	}
	evacuate_disabled_workspaces(compositor);
	sweets_layout_arrange(compositor);

	if (sweets_view_focused(compositor) == NULL) {
		struct sweets_output *current =
			sweets_output_current(compositor);
		if (current != NULL) {
			sweets_ws_focus(compositor,
				&current->workspaces[current
						->active_workspace]);
		}
	}
}

void sweets_view_assign_workspace_on(struct sweets_compositor *compositor,
	struct sweets_view *view, struct sweets_output *output, int index) {
	if (output == NULL) {
		// No outputs yet: keep the view detached but safely unlinked
		view->workspace = NULL;
		wl_list_init(&view->link);
		wlr_scene_node_set_enabled(&view->scene_tree->node, false);
		sweets_foreign_toplevel_update_outputs(view);
		sweets_foreign_toplevel_update_state(view);
		return;
	}
	struct sweets_workspace *workspace = &output->workspaces[index];
	view->workspace = workspace;
	sweets_workspace_reparent_view(view);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	// A focused group absorbs the new window as a tab next to its members;
	// otherwise it becomes master or appends to the stack
	struct sweets_group *group =
		sweets_group_insertion_target(compositor, workspace);
	if (group != NULL) {
		struct sweets_view *anchor = sweets_view_focused(compositor);
		wl_list_insert(&anchor->link, &view->link);
		sweets_group_add(group, view);
	} else if (compositor->config->new_window == SWEETS_NEW_WINDOW_STACK) {
		wl_list_insert(workspace->views.prev, &view->link);
	} else {
		wl_list_insert(&workspace->views, &view->link);
	}
}
