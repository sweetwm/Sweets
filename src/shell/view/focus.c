#include <stddef.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "ipc/event.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/tabbar.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/close.h"
#include "shell/view/minimize.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

void sweets_view_focus(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	if (sweets_session_lock_active(compositor)) {
		return;
	}
	// X11 No Input windows never take keyboard focus
	if (sweets_view_focus_intent(view) == SWEETS_FOCUS_NEVER) {
		return;
	}
	struct wlr_seat *seat = compositor->seat->wlr_seat;
	struct wlr_surface *surface = view->surface;
	struct wlr_surface *prev = seat->keyboard_state.focused_surface;
	if (prev == surface) {
		return;
	}
	if (sweets_trace_focus_enabled()) {
		const char *app_id = sweets_view_app_id(view);
		ptrdiff_t ws = -1;
		if (view->workspace != NULL) {
			ws = view->workspace->special
				     ? -2
				     : view->workspace - view->workspace->output
								 ->workspaces;
		}
		sweets_trace_focus("view_focus app=%s workspace=%td",
			app_id != NULL ? app_id : "(none)", ws);
	}
	struct sweets_view *prev_view = sweets_view_focused(compositor);
	// Remember where the pointer sat on the view we are leaving
	if (prev_view != NULL && prev_view != view) {
		double dx;
		double dy;
		if (sweets_cursor_view_offset(
			    compositor->seat, prev_view, &dx, &dy)) {
			prev_view->cursor_dx = dx;
			prev_view->cursor_dy = dy;
			prev_view->cursor_saved = true;
		}
	}
	// Deactivate the previously focused view
	if (prev_view != NULL && prev_view != view) {
		sweets_view_set_activated(prev_view, false);
	}

	// Raise for stacking (floating overlap)
	wlr_scene_node_raise_to_top(&view->scene_tree->node);
	sweets_view_set_activated(view, true);
	view->focus_stamp = ++compositor->focus_clock;
	view->urgent = false; // attention is satisfied once focused

	bool mid_close =
		sweets_close_snapshots_active(compositor, view->workspace);
	bool close_blocks_occlusion = sweets_close_snapshots_block_occlusion(
		compositor, view->workspace);
	if (!mid_close && prev_view != NULL && prev_view != view &&
		prev_view->revealed &&
		(view->revealed || prev_view->workspace != view->workspace)) {
		sweets_border_set_focused(prev_view, false);
	}

	if (!mid_close && view->revealed && !view->pending_dirty) {
		sweets_border_set_focused(view, true);
	}
	if (prev_view != NULL) {
		sweets_foreign_toplevel_update_state(prev_view);
	}
	sweets_foreign_toplevel_update_state(view);

	struct wlr_keyboard *keyboard = wlr_seat_get_keyboard(seat);
	if (keyboard != NULL) {
		wlr_seat_keyboard_notify_enter(seat, surface,
			keyboard->keycodes, keyboard->num_keycodes,
			&keyboard->modifiers);
	}
	sweets_ime_set_focus(compositor->seat, surface);

	if (view->workspace != NULL && !close_blocks_occlusion) {
		enum sweets_layout_kind layout = view->workspace->layout;
		if (view->group != NULL || layout == SWEETS_LAYOUT_MONOCLE ||
			layout == SWEETS_LAYOUT_DECK) {
			sweets_layout_apply_occlusion(view->workspace);
			sweets_tabbar_update(view->workspace);
		}
	}

	sweets_ipc_emit_focus(compositor, view);
}

void sweets_view_sync_focus_borders(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->output == NULL) {
		return;
	}
	struct sweets_view *focused =
		sweets_view_focused(workspace->output->compositor);
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->revealed) {
			sweets_border_set_focused(view, view == focused);
		}
	}
}

void sweets_view_set_urgent(struct sweets_view *view, bool urgent) {
	if (view == NULL || view->urgent == urgent) {
		return;
	}
	if (urgent && sweets_view_focused(view->compositor) == view) {
		return;
	}
	view->urgent = urgent;
	if (view->revealed) {
		sweets_border_set_focused(view, false);
	}
	// Repaint the tab strip so the urgent tab picks up its color
	if (view->group != NULL) {
		sweets_tabbar_update(view->workspace);
	}
}

void sweets_view_focus_active(struct sweets_compositor *compositor) {
	if (sweets_special_workspace_visible(compositor)) {
		struct sweets_view *view =
			sweets_special_workspace_cycle_focus(compositor, +1);
		if (view != NULL) {
			return;
		}
	}
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		sweets_view_clear_keyboard_focus(compositor);
		return;
	}
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	struct sweets_view *top = sweets_view_workspace_exclusive(ws, NULL);
	struct sweets_view *view;
	if (top == NULL) {
		wl_list_for_each (view, &ws->views, link) {
			if (!view->minimized) {
				top = view;
				break;
			}
		}
	}
	if (top == NULL) {
		sweets_view_clear_keyboard_focus(compositor);
		return;
	}
	sweets_view_focus(top);
}

struct sweets_view *sweets_view_at(struct sweets_compositor *compositor,
	double lx, double ly, struct wlr_surface **surface, double *sx,
	double *sy) {
	struct wlr_scene_node *node = wlr_scene_node_at(
		&compositor->scene->tree.node, lx, ly, sx, sy);
	if (node == NULL || node->type != WLR_SCENE_NODE_BUFFER) {
		return NULL;
	}
	struct wlr_scene_buffer *scene_buffer =
		wlr_scene_buffer_from_node(node);
	struct wlr_scene_surface *scene_surface =
		wlr_scene_surface_try_from_buffer(scene_buffer);
	if (scene_surface == NULL) {
		return NULL;
	}
	*surface = scene_surface->surface;

	// Each view tags its toplevel scene tree node with itself
	struct wlr_scene_tree *tree = node->parent;
	while (tree != NULL && tree->node.data == NULL) {
		tree = tree->node.parent;
	}
	return tree != NULL ? tree->node.data : NULL;
}

struct sweets_view *sweets_view_from_surface(
	struct sweets_compositor *compositor, struct wlr_surface *surface) {
	if (surface == NULL) {
		return NULL;
	}
	struct sweets_view *special =
		sweets_special_workspace_view_from_surface(compositor, surface);
	if (special != NULL) {
		return special;
	}
	struct wlr_surface *root = wlr_surface_get_root_surface(surface);

	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (size_t i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			struct sweets_workspace *workspace =
				&output->workspaces[i];
			struct sweets_view *view;
			wl_list_for_each (view, &workspace->views, link) {
				if (view->surface == root) {
					return view;
				}
			}
		}
	}
	return NULL;
}

struct sweets_view *sweets_view_focused(struct sweets_compositor *compositor) {
	struct wlr_surface *focused =
		compositor->seat->wlr_seat->keyboard_state.focused_surface;
	if (focused == NULL) {
		return NULL;
	}
	struct sweets_view *special =
		sweets_special_workspace_view_from_surface(compositor, focused);
	if (special != NULL) {
		return special;
	}
	// Only views on a visible (active) workspace can hold focus
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct sweets_workspace *ws =
			&output->workspaces[output->active_workspace];
		struct sweets_view *view;
		wl_list_for_each (view, &ws->views, link) {
			if (view->surface == focused) {
				return view;
			}
		}
	}
	return NULL;
}

void sweets_view_clear_keyboard_focus(struct sweets_compositor *compositor) {
	struct wlr_surface *focused =
		compositor->seat->wlr_seat->keyboard_state.focused_surface;
	struct sweets_view *prev =
		focused != NULL ? sweets_view_from_surface(compositor, focused)
				: NULL;
	if (prev != NULL && prev->revealed) {
		sweets_border_set_focused(prev, false);
	}
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
}

bool sweets_view_request_activate(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		sweets_session_lock_active(view->compositor)) {
		return false;
	}
	// Restore a minimized window before switching to and focusing it
	if (view->minimized) {
		sweets_view_set_minimized(view, false);
	}
	if (view->workspace->special) {
		if (!sweets_special_workspace_visible(view->compositor)) {
			sweets_special_workspace_toggle(view->compositor);
		}
		if (!sweets_special_workspace_visible(view->compositor)) {
			return false;
		}
		sweets_view_focus(view);
		return true;
	}
	struct sweets_output *output = view->workspace->output;
	ptrdiff_t index = view->workspace - output->workspaces;
	if (index < 0 || index >= SWEETS_WORKSPACE_COUNT) {
		return false;
	}
	if (index != output->active_workspace) {
		sweets_workspace_switch(view->compositor, output, (int)index);
	} else {
		sweets_output_activate(view->compositor, output);
	}
	sweets_view_focus(view);
	return true;
}

struct sweets_view *sweets_view_cycle_focus(
	struct sweets_compositor *compositor, int dir) {
	if (sweets_special_workspace_visible(compositor)) {
		return sweets_special_workspace_cycle_focus(compositor, dir);
	}
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		return NULL;
	}
	struct wl_list *list =
		&output->workspaces[output->active_workspace].views;
	if (wl_list_empty(list)) {
		return NULL;
	}
	struct sweets_view *current = sweets_view_focused(compositor);
	// A fullscreen or maximized window owns focus
	if (current != NULL && current->mode != SWEETS_VIEW_NORMAL) {
		return NULL;
	}
	struct wl_list *start =
		(current == NULL || current->workspace->output != output)
			? list
			: &current->link;
	// Step over minimized windows so cycling never lands on a hidden one
	struct wl_list *target = start;
	for (size_t i = 0; i < (size_t)wl_list_length(list); i++) {
		target = dir > 0 ? target->next : target->prev;
		if (target == list) {
			target = dir > 0 ? list->next : list->prev;
		}
		struct sweets_view *cand = wl_container_of(target, cand, link);
		if (!cand->minimized) {
			break;
		}
	}
	if (target == list || target == start) {
		return NULL;
	}
	struct sweets_view *next = wl_container_of(target, next, link);
	if (next->minimized) {
		return NULL;
	}
	sweets_view_focus(next);
	return next;
}

struct sweets_view *sweets_view_workspace_mru(
	struct sweets_workspace *workspace, struct sweets_view *except) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view == except || view->close_requested ||
			view->minimized) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

struct sweets_view *sweets_view_workspace_exclusive(
	struct sweets_workspace *workspace, struct sweets_view *except) {
	if (workspace == NULL) {
		return NULL;
	}
	struct sweets_view *maximized = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view == except) {
			continue;
		}
		if (view->mode == SWEETS_VIEW_FULLSCREEN) {
			return view;
		}
		if (view->mode == SWEETS_VIEW_MAXIMIZED && maximized == NULL) {
			maximized = view;
		}
	}
	return maximized;
}
