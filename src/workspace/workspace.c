#include <string.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "layout/layout.h"
#include "output.h"
#include "shell/resize_transaction.h"
#include "shell/view.h"
#include "workspace/workspace.h"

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

static struct sweets_output *workspace_owner_output(
	struct sweets_compositor *compositor, int index) {
	const char *name =
		sweets_config_workspace_monitor(compositor->config, index);
	return output_by_name(compositor, name);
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

void sweets_workspace_init(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		output->workspaces[i].output = output;
		wl_list_init(&output->workspaces[i].views);
	}
	int owned = first_owned_workspace(output);
	output->active_workspace = owned >= 0 ? owned : 0;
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

void sweets_output_activate(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	if (output != NULL) {
		compositor->active_output = output;
	}
}

void sweets_output_activate_at_cursor(struct sweets_compositor *compositor) {
	sweets_output_activate(compositor, output_at_cursor(compositor));
}

// Focus the front view of a workspace, or clear keyboard focus if it is empty
static void focus_workspace_front(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (wl_list_empty(&workspace->views)) {
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
		return;
	}
	struct sweets_view *top =
		wl_container_of(workspace->views.next, top, link);
	sweets_view_focus(top);
}

static void set_workspace_visible(
	struct sweets_output *output, int index, bool visible) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, visible);
	}
}

static void show_workspace(struct sweets_compositor *compositor,
	struct sweets_output *output, int index) {
	if (index == output->active_workspace) {
		return;
	}
	if (compositor->resize_workspace != NULL &&
		compositor->resize_workspace->output == output) {
		sweets_resize_transaction_cancel(compositor);
	}

	set_workspace_visible(output, output->active_workspace, false);
	output->active_workspace = index;
	set_workspace_visible(output, index, true);
}

static void migrate_workspace_to_owner(
	struct sweets_compositor *compositor, int index) {
	struct sweets_output *owner = workspace_owner_output(compositor, index);
	if (owner == NULL) {
		return;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output == owner) {
			continue;
		}
		struct sweets_view *view, *tmp;
		wl_list_for_each_safe (
			view, tmp, &output->workspaces[index].views, link) {
			if (compositor->resize_workspace == view->workspace) {
				sweets_resize_transaction_cancel(compositor);
			}
			wl_list_remove(&view->link);
			view->workspace = &owner->workspaces[index];
			wl_list_insert(
				&owner->workspaces[index].views, &view->link);
			wlr_scene_node_set_enabled(&view->scene_tree->node,
				index == owner->active_workspace);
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
		bool active_pinned =
			sweets_config_workspace_monitor(compositor->config,
				output->active_workspace) != NULL;
		if (first_owned >= 0 && !output_owns_workspace(output,
						output->active_workspace)) {
			show_workspace(compositor, output, first_owned);
		} else if (first_owned < 0 && active_pinned) {
			show_workspace(compositor, output,
				first_unowned_workspace(compositor));
		}
	}
	sweets_layout_arrange(compositor);

	struct sweets_output *current = sweets_output_current(compositor);
	if (current != NULL) {
		focus_workspace_front(compositor,
			&current->workspaces[current->active_workspace]);
	}
}

void sweets_view_assign_workspace(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		// No outputs yet: keep the view detached but safely unlinked
		view->workspace = NULL;
		wl_list_init(&view->link);
		wlr_scene_node_set_enabled(&view->scene_tree->node, false);
		return;
	}
	struct sweets_workspace *workspace =
		&output->workspaces[output->active_workspace];
	view->workspace = workspace;
	// "master": insert at the front so the new window becomes master
	// "stack": insert at the tail so the master stays put and the window
	// joins the bottom of the stack. The first window is master either way,
	// since an empty list's prev is its own head
	if (compositor->config->new_window == SWEETS_NEW_WINDOW_STACK) {
		wl_list_insert(workspace->views.prev, &view->link);
	} else {
		wl_list_insert(&workspace->views, &view->link);
	}
}

void sweets_workspace_switch(struct sweets_compositor *compositor,
	struct sweets_output *output, int index) {
	if (output == NULL || index < 0 || index >= SWEETS_WORKSPACE_COUNT) {
		return;
	}
	struct sweets_output *owner = workspace_owner_output(compositor, index);
	if (owner != NULL) {
		output = owner;
	}
	sweets_output_activate(compositor, output);
	if (index == output->active_workspace) {
		if (compositor->config->pointer_follow_workspace) {
			sweets_cursor_warp_to_output_center(
				compositor->seat, output);
		}
		focus_workspace_front(compositor, &output->workspaces[index]);
		return;
	}

	show_workspace(compositor, output, index);
	sweets_layout_arrange(compositor);
	if (compositor->config->pointer_follow_workspace) {
		sweets_cursor_warp_to_output_center(compositor->seat, output);
	}
	focus_workspace_front(compositor, &output->workspaces[index]);
}

void sweets_workspace_move_view(struct sweets_compositor *compositor,
	struct sweets_view *view, int index) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	if (index < 0 || index >= SWEETS_WORKSPACE_COUNT) {
		return;
	}
	struct sweets_output *source_output = view->workspace->output;
	struct sweets_output *output =
		workspace_owner_output(compositor, index);
	if (output == NULL) {
		output = source_output;
	}
	struct sweets_workspace *target = &output->workspaces[index];
	if (view->workspace == target) {
		return;
	}
	if (compositor->resize_workspace == view->workspace) {
		sweets_resize_transaction_cancel(compositor);
	}

	bool was_active =
		view->workspace ==
		&source_output->workspaces[source_output->active_workspace];
	wl_list_remove(&view->link);
	view->workspace = target;
	wl_list_insert(&target->views, &view->link);

	bool now_active = index == output->active_workspace;
	wlr_scene_node_set_enabled(&view->scene_tree->node, now_active);

	sweets_layout_arrange(compositor);
	if (was_active && (output != source_output || !now_active)) {
		focus_workspace_front(compositor,
			&source_output
				->workspaces[source_output->active_workspace]);
	}
}
