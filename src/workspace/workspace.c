#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "sweets/config.h"
#include "sweets/input.h"
#include "sweets/layout.h"
#include "sweets/output.h"
#include "sweets/resize_transaction.h"
#include "sweets/server.h"
#include "sweets/view.h"
#include "sweets/workspace.h"

void sweets_workspace_init(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		output->workspaces[i].output = output;
		wl_list_init(&output->workspaces[i].views);
	}
	output->active_workspace = 0;
}

struct sweets_output *sweets_output_current(struct sweets_server *server) {
	if (wl_list_empty(&server->outputs)) {
		return NULL;
	}
	struct wlr_cursor *cursor = server->seat->cursor;
	struct wlr_output *at = wlr_output_layout_output_at(
		server->output_layout, cursor->x, cursor->y);
	struct sweets_output *output;
	if (at != NULL) {
		wl_list_for_each (output, &server->outputs, link) {
			if (output->wlr_output == at) {
				return output;
			}
		}
	}
	return wl_container_of(server->outputs.next, output, link);
}

// Focus the front view of a workspace, or clear keyboard focus if it is empty
static void focus_workspace_front(
	struct sweets_server *server, struct sweets_workspace *workspace) {
	if (wl_list_empty(&workspace->views)) {
		wlr_seat_keyboard_notify_clear_focus(server->seat->wlr_seat);
		return;
	}
	struct sweets_view *top =
		wl_container_of(workspace->views.next, top, link);
	sweets_view_focus(top);
}

void sweets_view_assign_workspace(
	struct sweets_server *server, struct sweets_view *view) {
	struct sweets_output *output = sweets_output_current(server);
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
	if (server->config->new_window == SWEETS_NEW_WINDOW_STACK) {
		wl_list_insert(workspace->views.prev, &view->link);
	} else {
		wl_list_insert(&workspace->views, &view->link);
	}
}

void sweets_workspace_switch(
	struct sweets_server *server, struct sweets_output *output, int index) {
	if (output == NULL || index < 0 || index >= SWEETS_WORKSPACE_COUNT) {
		return;
	}
	if (index == output->active_workspace) {
		return;
	}
	if (server->resize_workspace != NULL &&
		server->resize_workspace->output == output) {
		sweets_resize_transaction_cancel(server);
	}

	struct sweets_view *view;
	wl_list_for_each (view,
		&output->workspaces[output->active_workspace].views, link) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	}
	output->active_workspace = index;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	}

	sweets_layout_arrange(server);
	focus_workspace_front(server, &output->workspaces[index]);
}

void sweets_workspace_move_view(
	struct sweets_server *server, struct sweets_view *view, int index) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	if (index < 0 || index >= SWEETS_WORKSPACE_COUNT) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *target = &output->workspaces[index];
	if (view->workspace == target) {
		return;
	}
	if (server->resize_workspace == view->workspace) {
		sweets_resize_transaction_cancel(server);
	}

	bool was_active = view->workspace ==
			  &output->workspaces[output->active_workspace];
	wl_list_remove(&view->link);
	view->workspace = target;
	wl_list_insert(&target->views, &view->link);

	bool now_active = index == output->active_workspace;
	wlr_scene_node_set_enabled(&view->scene_tree->node, now_active);

	sweets_layout_arrange(server);
	if (was_active && !now_active) {
		focus_workspace_front(
			server, &output->workspaces[output->active_workspace]);
	}
}
