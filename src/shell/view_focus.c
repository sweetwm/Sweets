#include <stddef.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xdg_shell.h>

#include "compositor.h"
#include "diagnostics/trace.h"
#include "input/ime.h"
#include "input/input.h"
#include "output.h"
#include "scene/border.h"
#include "session/lock.h"
#include "shell/close.h"
#include "shell/foreign_toplevel.h"
#include "shell/view.h"
#include "workspace/workspace.h"

// Finding views and giving them keyboard focus; the view lifecycle and its
// wlroots event listeners live in view.c

void sweets_view_focus(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	if (sweets_session_lock_active(compositor)) {
		return;
	}
	struct wlr_seat *seat = compositor->seat->wlr_seat;
	struct wlr_surface *surface = view->xdg_toplevel->base->surface;
	struct wlr_surface *prev = seat->keyboard_state.focused_surface;
	if (prev == surface) {
		return;
	}
	if (sweets_trace_focus_enabled()) {
		const char *app_id = view->xdg_toplevel->app_id;
		ptrdiff_t ws =
			view->workspace != NULL
				? view->workspace -
					  view->workspace->output->workspaces
				: -1;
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
	if (prev != NULL) {
		// Deactivate the previously focused toplevel
		struct wlr_xdg_toplevel *prev_toplevel =
			wlr_xdg_toplevel_try_from_wlr_surface(prev);
		if (prev_toplevel != NULL) {
			wlr_xdg_toplevel_set_activated(prev_toplevel, false);
		}
	}

	// Raise for stacking (floating overlap)
	wlr_scene_node_raise_to_top(&view->scene_tree->node);
	wlr_xdg_toplevel_set_activated(view->xdg_toplevel, true);
	view->focus_stamp = ++compositor->focus_clock;

	bool defer_border =
		sweets_close_snapshots_active(compositor, view->workspace);
	if (!defer_border && view->revealed && prev_view != NULL &&
		prev_view != view) {
		sweets_border_set_focused(prev_view, false);
	}

	if (!defer_border && view->revealed && !view->pending_dirty) {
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
}

void sweets_view_focus_active(struct sweets_compositor *compositor) {
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
		sweets_ime_set_focus(compositor->seat, NULL);
		return;
	}
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	if (wl_list_empty(&ws->views)) {
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
		sweets_ime_set_focus(compositor->seat, NULL);
		return;
	}
	struct sweets_view *top = wl_container_of(ws->views.next, top, link);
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
	struct wlr_surface *root = wlr_surface_get_root_surface(surface);
	struct wlr_xdg_toplevel *toplevel =
		wlr_xdg_toplevel_try_from_wlr_surface(root);
	if (toplevel == NULL) {
		return NULL;
	}

	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (size_t i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			struct sweets_workspace *workspace =
				&output->workspaces[i];
			struct sweets_view *view;
			wl_list_for_each (view, &workspace->views, link) {
				if (view->xdg_toplevel == toplevel) {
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
	// Only views on a visible (active) workspace can hold focus
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct sweets_workspace *ws =
			&output->workspaces[output->active_workspace];
		struct sweets_view *view;
		wl_list_for_each (view, &ws->views, link) {
			if (view->xdg_toplevel->base->surface == focused) {
				return view;
			}
		}
	}
	return NULL;
}

bool sweets_view_request_activate(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		sweets_session_lock_active(view->compositor)) {
		return false;
	}
	struct sweets_output *output = view->workspace->output;
	ptrdiff_t index = view->workspace - output->workspaces;
	if (index < 0 || index >= SWEETS_WORKSPACE_COUNT) {
		return false;
	}
	// Only switch when the view is hidden; switching re-runs pointer-follow
	// and would warp the cursor to the view center for an already-visible
	// window (Electron apps activate the window the pointer is already on)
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
	struct wl_list *target;
	if (current == NULL || current->workspace->output != output) {
		target = list->next;
	} else if (dir > 0) {
		target = current->link.next == list ? list->next
						    : current->link.next;
	} else {
		target = current->link.prev == list ? list->prev
						    : current->link.prev;
	}
	struct sweets_view *next = wl_container_of(target, next, link);
	sweets_view_focus(next);
	return next;
}

struct sweets_view *sweets_view_workspace_mru(
	struct sweets_workspace *workspace, struct sweets_view *except) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view == except || view->close_requested) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}
