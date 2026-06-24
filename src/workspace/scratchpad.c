#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/ime.h"
#include "input/input.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/display_mode.h"
#include "shell/view/resize_transaction.h"
#include "shell/view/view.h"
#include "workspace/scratchpad.h"
#include "workspace/workspace.h"
#include "workspace/workspace_internal.h"

static struct sweets_view *visible_scratchpad(
	struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct sweets_workspace *workspace =
			&output->workspaces[output->active_workspace];
		struct sweets_view *view;
		wl_list_for_each (view, &workspace->views, link) {
			if (view->scratchpad) {
				return view;
			}
		}
	}
	return NULL;
}

static struct sweets_view *workspace_scratchpad(
	struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			if (i == output->active_workspace) {
				continue;
			}
			struct sweets_view *view;
			wl_list_for_each (
				view, &output->workspaces[i].views, link) {
				if (view->scratchpad) {
					return view;
				}
			}
		}
	}
	return NULL;
}

static void hide(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_workspace *workspace = view->workspace;
	bool focused = sweets_view_focused(compositor) == view;

	if (workspace == compositor->resize_workspace) {
		sweets_resize_transaction_cancel(compositor);
	}
	if (focused) {
		sweets_view_set_activated(view, false);
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
		sweets_ime_set_focus(compositor->seat, NULL);
	}

	wl_list_remove(&view->link);
	wl_list_insert(compositor->scratchpad_views.prev, &view->link);
	view->workspace = NULL;
	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	sweets_layout_arrange(compositor);
	if (focused && workspace != NULL) {
		sweets_ws_focus(compositor, workspace);
	}
}

static void show(struct sweets_compositor *compositor, struct sweets_view *view,
	struct sweets_output *output) {
	struct sweets_workspace *workspace =
		&output->workspaces[output->active_workspace];

	wl_list_remove(&view->link);
	wl_list_insert(workspace->views.prev, &view->link);
	view->workspace = workspace;
	wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	sweets_layout_center_floating(view, output);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	sweets_layout_arrange(compositor);
	sweets_view_focus(view);
	if (compositor->config->pointer_follow_focus) {
		sweets_cursor_warp_to_view_center(compositor->seat, view);
	}
}

void sweets_scratchpad_move_focused(struct sweets_compositor *compositor) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->scratchpad || view->workspace == NULL) {
		return;
	}

	if (view->mode != SWEETS_VIEW_NORMAL) {
		sweets_view_set_mode(view, SWEETS_VIEW_NORMAL);
	}
	if (!view->floating) {
		sweets_view_toggle_floating(view);
	}
	view->scratchpad = true;
	hide(view);
}

void sweets_scratchpad_toggle(struct sweets_compositor *compositor) {
	struct sweets_view *view = visible_scratchpad(compositor);
	if (view != NULL) {
		hide(view);
		return;
	}
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		return;
	}
	if (!wl_list_empty(&compositor->scratchpad_views)) {
		view = wl_container_of(
			compositor->scratchpad_views.next, view, link);
	} else {
		view = workspace_scratchpad(compositor);
		if (view == NULL) {
			return;
		}
	}
	show(compositor, view, output);
}
