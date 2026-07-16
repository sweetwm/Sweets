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
#include "shell/view/close.h"
#include "shell/view/view.h"
#include "workspace/ext_workspace.h"
#include "workspace/workspace.h"
#include "workspace/workspace_internal.h"

_Static_assert(SWEETS_CONFIG_WORKSPACE_MAX == SWEETS_WORKSPACE_COUNT,
	"config workspace max must match compositor workspace count");

struct sweets_output *sweets_ws_owner_output(
	struct sweets_compositor *compositor, int index) {
	const char *name =
		sweets_config_workspace_monitor(compositor->config, index);
	return sweets_output_by_name(compositor, name);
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

int sweets_ws_first_owned(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		if (output_owns_workspace(output, i)) {
			return i;
		}
	}
	return -1;
}

int sweets_ws_first_unowned(struct sweets_compositor *compositor) {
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
	int owned = sweets_ws_first_owned(output);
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
		// A hidden workspace must not leave a fading ghost behind
		sweets_close_snapshots_supersede(
			output->compositor, &output->workspaces[index]);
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
