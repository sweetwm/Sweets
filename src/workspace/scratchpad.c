#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_output_layout.h>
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

struct sweets_scratchpad {
	struct wl_list views; // sweets_view.link
	struct sweets_output *output;
	struct wlr_scene_tree *overlay_tree;
	struct wlr_scene_tree *tree;
	struct wlr_scene_rect *overlay;
	bool visible;
};

static const float overlay_color[4] = {0.0f, 0.0f, 0.0f, 1.0f};

static struct sweets_scratchpad *state(
	const struct sweets_compositor *compositor) {
	return compositor->scratchpad;
}

static struct sweets_view *mru_view(struct sweets_scratchpad *scratchpad) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &scratchpad->views, link) {
		if (view->close_requested) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

static void sync_foreign_state(struct sweets_scratchpad *scratchpad) {
	struct sweets_view *view;
	wl_list_for_each (view, &scratchpad->views, link) {
		sweets_foreign_toplevel_update_outputs(view);
		sweets_foreign_toplevel_update_state(view);
	}
}

static void clear_scratchpad_focus(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	struct sweets_view *view;
	wl_list_for_each (view, &scratchpad->views, link) {
		sweets_view_set_activated(view, false);
	}
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
}

bool sweets_scratchpad_init(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = calloc(1, sizeof(*scratchpad));
	if (scratchpad == NULL) {
		return false;
	}
	wl_list_init(&scratchpad->views);
	scratchpad->overlay_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	scratchpad->tree = wlr_scene_tree_create(&compositor->scene->tree);
	if (scratchpad->overlay_tree == NULL || scratchpad->tree == NULL) {
		free(scratchpad);
		return false;
	}
	scratchpad->overlay = wlr_scene_rect_create(
		scratchpad->overlay_tree, 0, 0, overlay_color);
	if (scratchpad->overlay == NULL) {
		free(scratchpad);
		return false;
	}
	wlr_scene_node_set_enabled(&scratchpad->overlay_tree->node, false);
	wlr_scene_node_set_enabled(&scratchpad->tree->node, false);
	compositor->scratchpad = scratchpad;
	return true;
}

void sweets_scratchpad_finish(struct sweets_compositor *compositor) {
	free(compositor->scratchpad);
	compositor->scratchpad = NULL;
}

bool sweets_scratchpad_visible(const struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	return scratchpad != NULL && scratchpad->visible;
}

bool sweets_scratchpad_contains(const struct sweets_view *view) {
	return view != NULL && view->scratchpad;
}

bool sweets_scratchpad_has_pending_layout(
	const struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	if (scratchpad == NULL) {
		return false;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &scratchpad->views, link) {
		if (view->pending_dirty || view->transaction_waiting ||
			view->staged_dirty) {
			return true;
		}
	}
	return false;
}

struct sweets_output *sweets_scratchpad_output(
	struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	return scratchpad != NULL && scratchpad->visible ? scratchpad->output
							 : NULL;
}

void sweets_scratchpad_update(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	if (scratchpad == NULL) {
		return;
	}
	const float color[4] = {
		0.0f, 0.0f, 0.0f, compositor->config->scratchpad_opacity};
	wlr_scene_rect_set_color(scratchpad->overlay, color);
	if (scratchpad->output == NULL) {
		return;
	}
	struct wlr_box box;
	wlr_output_layout_get_box(compositor->output_layout,
		scratchpad->output->wlr_output, &box);
	wlr_scene_node_set_position(&scratchpad->overlay->node, box.x, box.y);
	wlr_scene_rect_set_size(scratchpad->overlay, box.width, box.height);
}

void sweets_scratchpad_arrange(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	if (scratchpad == NULL || !scratchpad->visible ||
		scratchpad->output == NULL) {
		return;
	}
	sweets_layout_arrange_scratchpad(
		compositor, scratchpad->output, &scratchpad->views);
}

static void show(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		return;
	}

	scratchpad->output = output;
	scratchpad->visible = true;
	sweets_scratchpad_update(compositor);
	wlr_scene_node_set_enabled(&scratchpad->overlay_tree->node, true);
	wlr_scene_node_set_enabled(&scratchpad->tree->node, true);
	sweets_scratchpad_arrange(compositor);
	sync_foreign_state(scratchpad);

	struct sweets_view *view = mru_view(scratchpad);
	if (view != NULL) {
		sweets_view_focus(view);
		if (compositor->config->pointer_follow_focus) {
			sweets_cursor_warp_to_view_center(
				compositor->seat, view);
		}
	}
}

static void hide(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	clear_scratchpad_focus(compositor);
	scratchpad->visible = false;
	wlr_scene_node_set_enabled(&scratchpad->overlay_tree->node, false);
	wlr_scene_node_set_enabled(&scratchpad->tree->node, false);
	sync_foreign_state(scratchpad);

	struct sweets_output *output = sweets_output_current(compositor);
	if (output != NULL) {
		sweets_ws_focus(compositor,
			&output->workspaces[output->active_workspace]);
	}
}

void sweets_scratchpad_place_view(struct sweets_view *view) {
	if (view == NULL || view->scratchpad) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	if (view->workspace != NULL && view->mode != SWEETS_VIEW_NORMAL) {
		sweets_view_set_mode(view, SWEETS_VIEW_NORMAL);
	}
	wl_list_remove(&view->link);
	view->workspace = NULL;
	view->scratchpad = true;
	view->floating = false;
	view->tile_w = 0;
	view->tile_h = 0;
	wlr_scene_node_reparent(
		&view->scene_tree->node, state(compositor)->tree);
	wl_list_insert(state(compositor)->views.prev, &view->link);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	sweets_layout_arrange(compositor);
	if (sweets_scratchpad_visible(compositor)) {
		sweets_view_focus(view);
		if (compositor->config->pointer_follow_focus) {
			sweets_cursor_warp_to_view_center(
				compositor->seat, view);
		}
	}
}

void sweets_scratchpad_move_focused(struct sweets_compositor *compositor) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->scratchpad || view->workspace == NULL) {
		return;
	}
	struct sweets_workspace *workspace = view->workspace;
	if (workspace == compositor->resize_workspace) {
		sweets_resize_transaction_cancel(compositor);
	}

	sweets_view_set_activated(view, false);
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
	sweets_scratchpad_place_view(view);

	if (!sweets_scratchpad_visible(compositor)) {
		sweets_ws_focus(compositor, workspace);
	}
}

void sweets_scratchpad_toggle(struct sweets_compositor *compositor) {
	if (sweets_scratchpad_visible(compositor)) {
		hide(compositor);
	} else {
		show(compositor);
	}
}

struct sweets_view *sweets_scratchpad_view_from_surface(
	struct sweets_compositor *compositor, struct wlr_surface *surface) {
	if (!sweets_scratchpad_visible(compositor) || surface == NULL) {
		return NULL;
	}
	struct wlr_surface *root = wlr_surface_get_root_surface(surface);
	struct sweets_view *view;
	wl_list_for_each (view, &state(compositor)->views, link) {
		if (view->surface == root) {
			return view;
		}
	}
	return NULL;
}

struct sweets_view *sweets_scratchpad_cycle_focus(
	struct sweets_compositor *compositor, int dir) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	if (scratchpad == NULL || !scratchpad->visible ||
		wl_list_empty(&scratchpad->views)) {
		return NULL;
	}
	struct sweets_view *current = sweets_view_focused(compositor);
	struct wl_list *target;
	if (current == NULL || !current->scratchpad) {
		target = scratchpad->views.next;
	} else if (dir > 0) {
		target = current->link.next == &scratchpad->views
				 ? scratchpad->views.next
				 : current->link.next;
	} else {
		target = current->link.prev == &scratchpad->views
				 ? scratchpad->views.prev
				 : current->link.prev;
	}
	struct sweets_view *next = wl_container_of(target, next, link);
	sweets_view_focus(next);
	return next;
}

void sweets_scratchpad_view_unmapped(struct sweets_compositor *compositor) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	if (scratchpad == NULL || !scratchpad->visible) {
		return;
	}
	if (wl_list_empty(&scratchpad->views)) {
		hide(compositor);
		return;
	}
	sweets_scratchpad_arrange(compositor);
	if (sweets_view_focused(compositor) == NULL) {
		sweets_view_focus(mru_view(scratchpad));
	}
}

void sweets_scratchpad_output_destroyed(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	struct sweets_scratchpad *scratchpad = state(compositor);
	if (scratchpad == NULL || scratchpad->output != output) {
		return;
	}
	scratchpad->output = sweets_output_current(compositor);
	if (scratchpad->output == NULL) {
		scratchpad->visible = false;
		wlr_scene_node_set_enabled(
			&scratchpad->overlay_tree->node, false);
		wlr_scene_node_set_enabled(&scratchpad->tree->node, false);
		sync_foreign_state(scratchpad);
		return;
	}
	sweets_scratchpad_update(compositor);
	sweets_scratchpad_arrange(compositor);
	sync_foreign_state(scratchpad);
}
