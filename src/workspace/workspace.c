#include <string.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "anim/layout/cover.h"
#include "anim/view/mode_cover.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/transition.h"
#include "output/output.h"
#include "scene/tabbar.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"
#include "workspace/ext_workspace.h"
#include "workspace/workspace.h"
#include "workspace/workspace_internal.h"

_Static_assert(SWEETS_CONFIG_WORKSPACE_MAX == SWEETS_WORKSPACE_COUNT,
	"config workspace max must match compositor workspace count");

static struct sweets_output *output_by_name(
	struct sweets_compositor *compositor, const char *name) {
	if (name == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (strcmp(output->wlr_output->name, name) == 0) {
			return output;
		}
	}
	return NULL;
}

struct sweets_output *sweets_ws_owner_output(
	struct sweets_compositor *compositor, int index) {
	const char *name =
		sweets_config_workspace_monitor(compositor->config, index);
	return output_by_name(compositor, name);
}

struct sweets_output *sweets_ws_output_showing(
	struct sweets_compositor *compositor, int index) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output->active_workspace == index) {
			return output;
		}
	}
	return NULL;
}

struct sweets_output *sweets_ws_output_holding(
	struct sweets_compositor *compositor, int index) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (!wl_list_empty(&output->workspaces[index].views)) {
			return output;
		}
	}
	return NULL;
}

static bool output_owns_workspace(struct sweets_output *output, int index) {
	const char *name = sweets_config_workspace_monitor(
		output->compositor->config, index);
	return name != NULL && strcmp(name, output->wlr_output->name) == 0;
}

static int first_owned_workspace(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		if (output_owns_workspace(output, i)) {
			return i;
		}
	}
	return -1;
}

static int first_unowned_workspace(struct sweets_compositor *compositor) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		if (sweets_config_workspace_monitor(compositor->config, i) ==
			NULL) {
			return i;
		}
	}
	return 0;
}

// Lowest workspace not shown by another output and not pinned elsewhere, so
// each monitor starts on a distinct workspace in shared mode
static int first_unshown_workspace(
	struct sweets_compositor *compositor, struct sweets_output *except) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		struct sweets_output *owner =
			sweets_ws_owner_output(compositor, i);
		if (owner != NULL && owner != except) {
			continue;
		}
		struct sweets_output *showing =
			sweets_ws_output_showing(compositor, i);
		if (showing != NULL && showing != except) {
			continue;
		}
		return i;
	}
	return 0;
}

void sweets_workspace_init(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		output->workspaces[i].output = output;
		output->workspaces[i].index = i;
		output->workspaces[i].master_percent = output->master_percent;
		for (int s = 0; s < SWEETS_DWINDLE_MAX_SPLITS; s++) {
			output->workspaces[i].dwindle_ratio[s] =
				output->dwindle_ratio[s];
		}
		for (int r = 0; r < SWEETS_GRID_MAX_ROWS; r++) {
			output->workspaces[i].grid_row_weight[r] = 1.0;
		}
		output->workspaces[i].layout =
			output->compositor->config->default_layout;
		output->workspaces[i].master_position =
			output->compositor->config->default_master_position;
		sweets_layout_transition_init(&output->workspaces[i]);
		output->workspaces[i].normal_tree = NULL;
		output->workspaces[i].float_tree = NULL;
		output->workspaces[i].cursor_saved = false;
		wl_list_init(&output->workspaces[i].views);
	}
	int owned = first_owned_workspace(output);
	if (owned >= 0) {
		output->active_workspace = owned;
	} else if (output->compositor->config->workspace_mode ==
		   SWEETS_WORKSPACE_SHARED) {
		output->active_workspace =
			first_unshown_workspace(output->compositor, output);
	} else {
		output->active_workspace = 0;
	}
}

static struct sweets_output *output_at_cursor(
	struct sweets_compositor *compositor) {
	if (compositor->seat == NULL || compositor->seat->cursor == NULL) {
		return NULL;
	}
	struct wlr_cursor *cursor = compositor->seat->cursor;
	struct wlr_output *at = wlr_output_layout_output_at(
		compositor->output_layout, cursor->x, cursor->y);
	struct sweets_output *output;
	if (at != NULL) {
		wl_list_for_each (output, &compositor->outputs, link) {
			if (output->wlr_output == at) {
				return output;
			}
		}
	}
	return NULL;
}

struct sweets_output *sweets_output_current(
	struct sweets_compositor *compositor) {
	if (wl_list_empty(&compositor->outputs)) {
		return NULL;
	}
	if (compositor->active_output != NULL) {
		return compositor->active_output;
	}
	struct sweets_output *cursor_output = output_at_cursor(compositor);
	if (cursor_output != NULL) {
		return cursor_output;
	}
	struct sweets_output *output;
	return wl_container_of(compositor->outputs.next, output, link);
}

bool sweets_workspace_is_visible(const struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->output == NULL) {
		return false;
	}
	if (workspace->special) {
		return workspace->visible;
	}
	return workspace->index == workspace->output->active_workspace;
}

double sweets_workspace_master_percent(
	const struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return 0.0;
	}
	if (workspace->special) {
		return workspace->master_percent;
	}
	return workspace->output != NULL ? workspace->output->master_percent
					 : 0.0;
}

void sweets_workspace_set_master_percent(
	struct sweets_workspace *workspace, double percent) {
	if (workspace == NULL) {
		return;
	}
	if (workspace->special) {
		workspace->master_percent = percent;
	} else if (workspace->output != NULL) {
		workspace->output->master_percent = percent;
	}
}

static double *dwindle_ratio_store(struct sweets_workspace *workspace) {
	if (workspace->special) {
		return workspace->dwindle_ratio;
	}
	return workspace->output != NULL ? workspace->output->dwindle_ratio
					 : NULL;
}

double sweets_workspace_dwindle_ratio(
	const struct sweets_workspace *workspace, int split) {
	if (workspace == NULL) {
		return 50.0;
	}
	// Split 0 is the master column, shared with tile
	if (split <= 0) {
		return sweets_workspace_master_percent(workspace);
	}
	if (split >= SWEETS_DWINDLE_MAX_SPLITS) {
		return 50.0;
	}
	const double *store =
		dwindle_ratio_store((struct sweets_workspace *)workspace);
	return store != NULL ? store[split] : 50.0;
}

void sweets_workspace_set_dwindle_ratio(
	struct sweets_workspace *workspace, int split, double percent) {
	if (workspace == NULL) {
		return;
	}
	if (split <= 0) {
		sweets_workspace_set_master_percent(workspace, percent);
		return;
	}
	if (split >= SWEETS_DWINDLE_MAX_SPLITS) {
		return;
	}
	double *store = dwindle_ratio_store(workspace);
	if (store != NULL) {
		store[split] = percent;
	}
}

static double *grid_row_weight_store(struct sweets_workspace *workspace) {
	if (workspace->special) {
		return workspace->grid_row_weight;
	}
	return workspace->output != NULL ? workspace->output->grid_row_weight
					 : NULL;
}

double sweets_workspace_grid_row_weight(
	const struct sweets_workspace *workspace, int row) {
	if (workspace == NULL || row < 0 || row >= SWEETS_GRID_MAX_ROWS) {
		return 1.0;
	}
	const double *store =
		grid_row_weight_store((struct sweets_workspace *)workspace);
	return store != NULL ? store[row] : 1.0;
}

void sweets_workspace_set_grid_row_weight(
	struct sweets_workspace *workspace, int row, double weight) {
	if (workspace == NULL || row < 0 || row >= SWEETS_GRID_MAX_ROWS) {
		return;
	}
	double *store = grid_row_weight_store(workspace);
	if (store != NULL) {
		store[row] = weight;
	}
}

struct wlr_scene_tree *sweets_workspace_normal_tree(
	struct sweets_workspace *workspace) {
	if (workspace != NULL && workspace->normal_tree != NULL) {
		return workspace->normal_tree;
	}
	return workspace != NULL && workspace->output != NULL
		       ? workspace->output->compositor->normal_tree
		       : NULL;
}

struct wlr_scene_tree *sweets_workspace_float_tree(
	struct sweets_workspace *workspace) {
	if (workspace != NULL && workspace->float_tree != NULL) {
		return workspace->float_tree;
	}
	return workspace != NULL && workspace->output != NULL
		       ? workspace->output->compositor->float_tree
		       : NULL;
}

void sweets_workspace_reparent_view(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	struct wlr_scene_tree *parent =
		view->floating ? sweets_workspace_float_tree(view->workspace)
			       : sweets_workspace_normal_tree(view->workspace);
	if (parent != NULL) {
		wlr_scene_node_reparent(&view->scene_tree->node, parent);
	}
}

struct sweets_workspace *sweets_output_active_workspace(
	struct sweets_output *output) {
	return output != NULL ? &output->workspaces[output->active_workspace]
			      : NULL;
}

void sweets_output_activate(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	if (output != NULL) {
		compositor->active_output = output;
	}
}

void sweets_output_activate_at_cursor(struct sweets_compositor *compositor) {
	sweets_output_activate(compositor, output_at_cursor(compositor));
}

void sweets_ws_focus(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	// A fullscreen/maximized window owns focus on its workspace, else the
	// MRU
	struct sweets_view *target =
		sweets_view_workspace_exclusive(workspace, NULL);
	if (target == NULL) {
		target = sweets_view_workspace_mru(workspace, NULL);
	}
	if (target != NULL) {
		sweets_view_focus(target);
	} else {
		sweets_view_clear_keyboard_focus(compositor);
	}
}

void sweets_ws_set_visible(
	struct sweets_output *output, int index, bool visible) {
	if (!visible) {
		sweets_layout_cover_finish(&output->workspaces[index]);
		sweets_mode_cover_finish(&output->workspaces[index], false);
	}
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		wlr_scene_node_set_enabled(
			&view->scene_tree->node, visible && !view->minimized);
	}
	// active_workspace may not point here yet, so drive the bar explicitly
	if (visible) {
		sweets_tabbar_update(&output->workspaces[index]);
	} else {
		sweets_tabbar_hide(&output->workspaces[index]);
	}
}

void sweets_ws_show(struct sweets_compositor *compositor,
	struct sweets_output *output, int index) {
	if (index == output->active_workspace) {
		return;
	}
	sweets_resize_grab_abort(compositor);

	int old_index = output->active_workspace;
	sweets_ws_set_visible(output, old_index, false);
	output->active_workspace = index;
	sweets_ws_set_visible(output, index, true);

	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[old_index].views, link) {
		sweets_foreign_toplevel_update_state(view);
	}
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		sweets_foreign_toplevel_update_state(view);
	}
	sweets_ext_workspace_update(&output->workspaces[old_index]);
	sweets_ext_workspace_update(&output->workspaces[index]);
}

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
		int first_owned = first_owned_workspace(output);

		struct sweets_output *active_owner = sweets_ws_owner_output(
			compositor, output->active_workspace);
		bool active_owned_by_other =
			active_owner != NULL && active_owner != output;
		if (first_owned >= 0 && active_owned_by_other) {
			sweets_ws_show(compositor, output, first_owned);
		} else if (first_owned < 0 && active_owned_by_other) {
			sweets_ws_show(compositor, output,
				first_unowned_workspace(compositor));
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
