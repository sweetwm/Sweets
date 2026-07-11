#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "anim/workspace_slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "input/seat/grab.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"
#include "workspace/workspace_internal.h"

struct sweets_special_workspace {
	struct sweets_workspace workspace;
	struct wlr_scene_tree *tree;
	struct wlr_scene_rect *dimmer;
};

static struct sweets_special_workspace *state(
	const struct sweets_compositor *compositor) {
	return compositor->special_workspace;
}

static struct sweets_view *mru_view(struct sweets_special_workspace *special) {
	return sweets_view_workspace_mru(&special->workspace, NULL);
}

static void sync_foreign_state(struct sweets_special_workspace *special) {
	struct sweets_view *view;
	wl_list_for_each (view, &special->workspace.views, link) {
		sweets_foreign_toplevel_update_outputs(view);
		sweets_foreign_toplevel_update_state(view);
	}
}

static void clear_special_focus(struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	struct sweets_view *view;
	wl_list_for_each (view, &special->workspace.views, link) {
		sweets_view_set_activated(view, false);
	}
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
}

bool sweets_special_workspace_init(struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = calloc(1, sizeof(*special));
	if (special == NULL) {
		return false;
	}
	struct sweets_workspace *workspace = &special->workspace;
	workspace->index = -1;
	workspace->special = true;
	workspace->master_percent = compositor->config->master_percent;
	for (int s = 0; s < SWEETS_DWINDLE_MAX_SPLITS; s++) {
		workspace->dwindle_ratio[s] = 50.0; // even splits until resized
	}
	for (int r = 0; r < SWEETS_GRID_MAX_ROWS; r++) {
		workspace->grid_row_weight[r] = 1.0; // even rows until resized
	}
	workspace->layout = compositor->config->default_layout;
	workspace->master_position =
		compositor->config->default_master_position;
	wl_list_init(&workspace->views);

	special->tree = wlr_scene_tree_create(&compositor->scene->tree);
	if (special->tree == NULL) {
		free(special);
		return false;
	}
	special->dimmer = wlr_scene_rect_create(
		special->tree, 0, 0, compositor->config->special_dim);
	workspace->normal_tree = wlr_scene_tree_create(special->tree);
	workspace->float_tree = wlr_scene_tree_create(special->tree);
	if (special->dimmer == NULL || workspace->normal_tree == NULL ||
		workspace->float_tree == NULL) {
		wlr_scene_node_destroy(&special->tree->node);
		free(special);
		return false;
	}
	wlr_scene_node_set_enabled(&special->tree->node, false);
	compositor->special_workspace = special;
	return true;
}

void sweets_special_workspace_finish(struct sweets_compositor *compositor) {
	free(compositor->special_workspace);
	compositor->special_workspace = NULL;
}

bool sweets_special_workspace_visible(
	const struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	return special != NULL && special->workspace.visible;
}

bool sweets_special_workspace_contains(const struct sweets_view *view) {
	struct sweets_special_workspace *special =
		view != NULL ? state(view->compositor) : NULL;
	return special != NULL && view->workspace == &special->workspace;
}

struct sweets_workspace *sweets_special_workspace(
	struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	return special != NULL ? &special->workspace : NULL;
}

void sweets_special_workspace_update(struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL || special->workspace.output == NULL) {
		return;
	}
	struct wlr_box box;
	wlr_output_layout_get_box(compositor->output_layout,
		special->workspace.output->wlr_output, &box);
	wlr_scene_rect_set_color(
		special->dimmer, compositor->config->special_dim);
	wlr_scene_node_set_position(&special->dimmer->node, box.x, box.y);
	wlr_scene_rect_set_size(special->dimmer, box.width, box.height);
}

void sweets_special_workspace_arrange(struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL || !special->workspace.visible ||
		special->workspace.output == NULL) {
		return;
	}
	sweets_layout_arrange_workspace(
		compositor, special->workspace.output, &special->workspace);
}

void sweets_special_workspace_assign_view(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL) {
		return;
	}
	struct sweets_workspace *workspace = &special->workspace;
	if (workspace->output == NULL) {
		workspace->output = sweets_output_current(compositor);
	}
	if (view->workspace != NULL) {
		wl_list_remove(&view->link);
	}
	view->workspace = workspace;
	sweets_workspace_reparent_view(view);
	if (compositor->config->new_window == SWEETS_NEW_WINDOW_STACK) {
		wl_list_insert(workspace->views.prev, &view->link);
	} else {
		wl_list_insert(&workspace->views, &view->link);
	}
	wlr_scene_node_set_enabled(&view->scene_tree->node,
		workspace->visible && !view->minimized);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
}

static void show(struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	struct sweets_output *output = sweets_output_current(compositor);
	if (special == NULL || output == NULL) {
		return;
	}

	special->workspace.output = output;
	special->workspace.visible = true;
	sweets_special_workspace_update(compositor);
	wlr_scene_node_set_enabled(&special->tree->node, true);
	sync_foreign_state(special);
	sweets_layout_arrange(compositor);

	struct sweets_view *view = mru_view(special);
	if (view != NULL) {
		sweets_view_focus(view);
		if (compositor->config->pointer_follow_focus) {
			sweets_cursor_warp_to_view_center(
				compositor->seat, view);
		}
	} else {
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
		sweets_ime_set_focus(compositor->seat, NULL);
	}
}

static void hide(struct sweets_compositor *compositor) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL) {
		return;
	}
	sweets_resize_grab_abort(compositor);
	clear_special_focus(compositor);
	special->workspace.visible = false;
	wlr_scene_node_set_enabled(&special->tree->node, false);
	special->workspace.output = NULL;
	sync_foreign_state(special);

	struct sweets_output *output = sweets_output_current(compositor);
	if (output != NULL) {
		sweets_ws_focus(compositor,
			&output->workspaces[output->active_workspace]);
	}
}

void sweets_special_workspace_toggle(struct sweets_compositor *compositor) {
	sweets_ws_slide_prepare_mutation(sweets_output_current(compositor));
	if (sweets_special_workspace_visible(compositor)) {
		hide(compositor);
	} else {
		show(compositor);
	}
}

void sweets_special_workspace_move_focused(
	struct sweets_compositor *compositor) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || sweets_special_workspace_contains(view) ||
		view->workspace == NULL) {
		return;
	}
	struct sweets_workspace *source = view->workspace;
	sweets_ws_slide_prepare_view_mutation(view);
	sweets_resize_grab_abort(compositor);

	sweets_view_set_activated(view, false);
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
	sweets_special_workspace_assign_view(view);
	sweets_layout_arrange(compositor);

	if (sweets_special_workspace_visible(compositor)) {
		sweets_view_focus(view);
		if (compositor->config->pointer_follow_focus) {
			sweets_cursor_warp_to_view_center(
				compositor->seat, view);
		}
		return;
	}
	sweets_ws_focus(compositor, source);
}

void sweets_special_workspace_view_unmapped(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL || workspace != &special->workspace ||
		!workspace->visible) {
		return;
	}
	if (wl_list_empty(&workspace->views)) {
		hide(compositor);
		return;
	}
	sweets_layout_arrange(compositor);
	if (sweets_view_focused(compositor) == NULL) {
		sweets_view_focus(mru_view(special));
	}
}

void sweets_special_workspace_output_destroyed(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL || special->workspace.output != output) {
		return;
	}
	special->workspace.output = sweets_output_current(compositor);
	if (special->workspace.output == NULL) {
		special->workspace.visible = false;
		wlr_scene_node_set_enabled(&special->tree->node, false);
		sync_foreign_state(special);
		return;
	}
	sweets_special_workspace_update(compositor);
	sweets_layout_arrange(compositor);
	sync_foreign_state(special);
}

struct sweets_view *sweets_special_workspace_view_from_surface(
	struct sweets_compositor *compositor, struct wlr_surface *surface) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL || !special->workspace.visible || surface == NULL) {
		return NULL;
	}
	struct wlr_surface *root = wlr_surface_get_root_surface(surface);
	struct sweets_view *view;
	wl_list_for_each (view, &special->workspace.views, link) {
		if (view->surface == root) {
			return view;
		}
	}
	return NULL;
}

struct sweets_view *sweets_special_workspace_cycle_focus(
	struct sweets_compositor *compositor, int dir) {
	struct sweets_special_workspace *special = state(compositor);
	if (special == NULL || !special->workspace.visible ||
		wl_list_empty(&special->workspace.views)) {
		return NULL;
	}
	struct sweets_view *current = sweets_view_focused(compositor);
	struct wl_list *target;
	if (current == NULL || current->workspace != &special->workspace) {
		target = special->workspace.views.next;
	} else if (dir > 0) {
		target = current->link.next == &special->workspace.views
				 ? special->workspace.views.next
				 : current->link.next;
	} else {
		target = current->link.prev == &special->workspace.views
				 ? special->workspace.views.prev
				 : current->link.prev;
	}
	struct sweets_view *next = wl_container_of(target, next, link);
	sweets_view_focus(next);
	return next;
}
