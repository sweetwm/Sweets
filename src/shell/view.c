#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/layout.h"
#include "output.h"
#include "scene/border.h"
#include "shell/close.h"
#include "shell/popup.h"
#include "shell/resize_transaction.h"
#include "shell/transaction.h"
#include "shell/view.h"
#include "workspace/workspace.h"

void sweets_view_focus(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	struct wlr_seat *seat = compositor->seat->wlr_seat;
	struct wlr_surface *surface = view->xdg_toplevel->base->surface;
	struct wlr_surface *prev = seat->keyboard_state.focused_surface;
	if (prev == surface) {
		return;
	}
	struct sweets_view *prev_view = sweets_view_focused(compositor);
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

	struct wlr_keyboard *keyboard = wlr_seat_get_keyboard(seat);
	if (keyboard != NULL) {
		wlr_seat_keyboard_notify_enter(seat, surface,
			keyboard->keycodes, keyboard->num_keycodes,
			&keyboard->modifiers);
	}
}

void sweets_view_focus_active(struct sweets_compositor *compositor) {
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
		return;
	}
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	if (wl_list_empty(&ws->views)) {
		wlr_seat_keyboard_notify_clear_focus(
			compositor->seat->wlr_seat);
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

// Center of a view's on-screen box in layout coords
static void view_center(struct sweets_view *view, int *cx, int *cy) {
	int w, h;
	if (view->floating) {
		struct wlr_box geo = view->xdg_toplevel->base->geometry;
		w = geo.width;
		h = geo.height;
	} else {
		int border = view->compositor->config->border_width;
		w = view->tile_w + 2 * border;
		h = view->tile_h + 2 * border;
	}
	*cx = view->scene_tree->node.x + w / 2;
	*cy = view->scene_tree->node.y + h / 2;
}

struct sweets_view *sweets_view_focus_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	struct sweets_view *current = sweets_view_focused(compositor);

	// No reference window: fall back to the front of this workspace
	if (current == NULL) {
		if (!wl_list_empty(&ws->views)) {
			struct sweets_view *front =
				wl_container_of(ws->views.next, front, link);
			sweets_view_focus(front);
			return front;
		}
		return NULL;
	}

	int cur_cx, cur_cy;
	view_center(current, &cur_cx, &cur_cy);

	// Candidate selection differs by axis
	struct sweets_view *best = NULL;
	int best_along = 0;
	uint32_t best_stamp = 0;
	long best_cost = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view == current || view->floating) {
			continue;
		}
		int cx, cy;
		view_center(view, &cx, &cy);
		int along = (cx - cur_cx) * dx + (cy - cur_cy) * dy;
		if (along <= 0) {
			continue;
		}
		if (dx != 0) {
			if (best == NULL || along < best_along ||
				(along == best_along &&
					view->focus_stamp > best_stamp)) {
				best = view;
				best_along = along;
				best_stamp = view->focus_stamp;
			}
		} else {
			long cost = (long)along + labs(cx - cur_cx);
			if (best == NULL || cost < best_cost) {
				best = view;
				best_cost = cost;
			}
		}
	}
	if (best != NULL) {
		sweets_view_focus(best);
		return best;
	}
	return NULL;
}

static int frame_callback_count(struct wlr_surface *surface) {
	int count = 0;
	struct wl_list *list = &surface->current.frame_callback_list;
	for (struct wl_list *link = list->next; link != list;
		link = link->next) {
		count++;
	}
	return count;
}

static void trace_view(struct sweets_view *view, const char *event) {
	if (!sweets_trace_reveal_enabled()) {
		return;
	}
	struct wlr_xdg_surface *xdg_surface = view->xdg_toplevel->base;
	struct wlr_surface *surface = xdg_surface->surface;
	struct wlr_box geo = xdg_surface->geometry;
	const char *app_id = view->xdg_toplevel->app_id;
	sweets_trace_reveal(
		"view=%p +%.1fms %s app=%s commits=%u initial=%d mapped=%d "
		"revealed=%d pending=%d geo=%dx%d pending_slot=%dx%d "
		"frame_callbacks=%d",
		(void *)view, sweets_timer_elapsed_ms(&view->created_at), event,
		app_id ? app_id : "(none)", view->commit_count,
		xdg_surface->initial_commit, surface->mapped, view->revealed,
		view->pending_dirty, geo.width, geo.height, view->pending_w,
		view->pending_h, frame_callback_count(surface));
}

static void view_handle_map(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, map);
	trace_view(view, "map");

	if (view->workspace == NULL) {
		sweets_view_assign_workspace(view->compositor, view);
		sweets_layout_arrange(view->compositor);
		sweets_view_focus(view);
		if (view->compositor->config->pointer_follow_new_window) {
			sweets_cursor_warp_to_view_center(
				view->compositor->seat, view);
		}
	}

	const char *app_id = view->xdg_toplevel->app_id;
	wlr_log(WLR_INFO, "view mapped: %s", app_id ? app_id : "(no app-id)");
}

static struct sweets_view *workspace_mru_view_except(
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

static void view_handle_unmap(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, unmap);
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_workspace *workspace = view->workspace;
	struct sweets_view *focus_target =
		workspace != NULL ? workspace_mru_view_except(workspace, view)
				  : NULL;
	trace_view(view, "unmap");

	// Stop an in-flight drag before the view leaves the layout.
	if (view->workspace == compositor->resize_workspace) {
		sweets_resize_transaction_cancel(compositor);
	}
	sweets_grab_cancel_view(compositor->seat, view);
	sweets_close_snapshot_detach(view, workspace);

	wl_list_remove(&view->link);
	wl_list_init(&view->link);
	view->workspace = NULL;

	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	view->revealed = false;
	sweets_transaction_cancel(view);
	view->pending_dirty = false;
	view->staged_dirty = false;

	if (workspace != NULL) {
		struct sweets_output *output = workspace->output;
		struct sweets_workspace *active =
			&output->workspaces[output->active_workspace];
		if (workspace == active && focus_target != NULL) {
			sweets_view_focus(focus_target);
		} else if (workspace == active) {
			wlr_seat_keyboard_notify_clear_focus(
				compositor->seat->wlr_seat);
		}
	}

	sweets_layout_arrange(compositor);
	sweets_close_snapshots_maybe_finish(compositor, workspace);
}

static void view_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, commit);
	view->commit_count++;
	trace_view(view, "commit");

	if (view->xdg_toplevel->base->initial_commit) {
		if (view->compositor->resize_workspace != NULL) {
			sweets_resize_transaction_cancel(view->compositor);
		}
		sweets_view_assign_workspace(view->compositor, view);
		sweets_layout_arrange(view->compositor);
		sweets_view_focus(view);
		if (view->compositor->config->pointer_follow_new_window) {
			sweets_cursor_warp_to_view_center(
				view->compositor->seat, view);
		}
		return;
	}
	if (sweets_resize_transaction_handle_commit(view)) {
		return;
	}

	if (view->floating) {
		// Floating keeps its natural size: wrap the border around the
		// committed buffer
		struct wlr_box geo = view->xdg_toplevel->base->geometry;
		sweets_border_set_content(view, geo.width, geo.height);
		return;
	}

	struct wlr_box geo = view->xdg_toplevel->base->geometry;
	if (view->pending_dirty && geo.width >= view->pending_w &&
		geo.height >= view->pending_h) {
		trace_view(view,
			view->revealed ? "apply-pending" : "first-reveal");
		if (!view->revealed &&
			sweets_transaction_defer_first_reveal(view)) {
			return;
		}
		sweets_transaction_apply_pending(view);
		sweets_close_snapshots_maybe_finish(
			view->compositor, view->workspace);
	} else if (view->tile_w > 0 && view->tile_h > 0) {
		// Keep the border pinned to the (current) slot
		sweets_border_set_content(view, view->tile_w, view->tile_h);
	}
}

static void view_handle_new_popup(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, new_popup);
	struct wlr_xdg_popup *xdg_popup = data;
	struct wlr_output *output =
		view->workspace != NULL ? view->workspace->output->wlr_output
					: NULL;
	sweets_popup_create(
		view->compositor, xdg_popup, view->surface_tree, output);
}

static void view_handle_request_move(struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_move);
	sweets_grab_begin_move(view->compositor->seat, view);
}

static void view_handle_request_resize(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_resize);
	struct wlr_xdg_toplevel_resize_event *event = data;
	sweets_grab_begin_resize(view->compositor->seat, view, event->edges);
}

static void view_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, destroy);
	trace_view(view, "destroy");
	if (view->workspace == view->compositor->resize_workspace) {
		sweets_resize_transaction_cancel(view->compositor);
	}
	sweets_grab_cancel_view(view->compositor->seat, view);

	if (view->workspace != NULL) {
		wl_list_remove(&view->link);
	}
	wl_list_remove(&view->map.link);
	wl_list_remove(&view->unmap.link);
	wl_list_remove(&view->commit.link);
	wl_list_remove(&view->destroy.link);
	wl_list_remove(&view->new_popup.link);
	wl_list_remove(&view->request_move.link);
	wl_list_remove(&view->request_resize.link);
	sweets_transaction_destroy(view);

	if (view->close_snapshot != NULL) {
		wlr_scene_node_destroy(&view->close_snapshot->node);
		view->close_snapshot = NULL;
	}
	if (view->close_snapshot_timer != NULL) {
		wl_event_source_remove(view->close_snapshot_timer);
		view->close_snapshot_timer = NULL;
	}
	wlr_scene_node_destroy(&view->scene_tree->node);
	free(view);
}

void sweets_view_create(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel) {
	struct sweets_view *view = calloc(1, sizeof(*view));
	if (view == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate view");
		return;
	}
	view->compositor = compositor;
	view->xdg_toplevel = xdg_toplevel;
	view->stack_weight = 1.0;
	sweets_timer_start(&view->created_at);
	trace_view(view, "create");

	view->scene_tree = wlr_scene_tree_create(compositor->normal_tree);
	view->scene_tree->node.data = view;

	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	view->surface_tree = wlr_scene_xdg_surface_create(
		view->scene_tree, xdg_toplevel->base);
	xdg_toplevel->base->data = view->surface_tree;
	sweets_border_create(view);

	view->map.notify = view_handle_map;
	wl_signal_add(&xdg_toplevel->base->surface->events.map, &view->map);
	view->unmap.notify = view_handle_unmap;
	wl_signal_add(&xdg_toplevel->base->surface->events.unmap, &view->unmap);
	view->commit.notify = view_handle_commit;
	wl_signal_add(
		&xdg_toplevel->base->surface->events.commit, &view->commit);
	view->destroy.notify = view_handle_destroy;
	wl_signal_add(&xdg_toplevel->events.destroy, &view->destroy);
	view->new_popup.notify = view_handle_new_popup;
	wl_signal_add(&xdg_toplevel->base->events.new_popup, &view->new_popup);
	view->request_move.notify = view_handle_request_move;
	wl_signal_add(&xdg_toplevel->events.request_move, &view->request_move);
	view->request_resize.notify = view_handle_request_resize;
	wl_signal_add(
		&xdg_toplevel->events.request_resize, &view->request_resize);
}
