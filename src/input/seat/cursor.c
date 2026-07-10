#include <limits.h>
#include <linux/input-event-codes.h>
#include <stdio.h>
#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_layer_shell_v1.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/util/edges.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/protocols/pointer_constraints.h"
#include "input/seat/grab.h"
#include "layout/group/group.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/tabbar.h"
#include "session/idle.h"
#include "shell/layer_shell.h"
#include "shell/view/close.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

#define SWEETS_CSD_CLOSE_TOP_BAND 72.0
#define SWEETS_CSD_CLOSE_EDGE_BAND 128.0
#define SWEETS_CURSOR_DEFAULT_DEBOUNCE_MS 100

struct visible_bounds {
	struct sweets_view *view;
	bool found;
	int min_x, min_y;
	int max_x, max_y;
};

static void cancel_pending_default(struct sweets_seat *seat) {
	if (seat->cursor_default_timer != NULL) {
		wl_event_source_timer_update(seat->cursor_default_timer, 0);
	}
}

static void set_default_now(struct sweets_seat *seat) {
	sweets_trace_cursor("set default now");
	cancel_pending_default(seat);
	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, "default");
}

static void arm_default_soon(struct sweets_seat *seat) {
	sweets_trace_cursor("arm default (debounce)");
	if (seat->cursor_default_timer != NULL) {
		wl_event_source_timer_update(seat->cursor_default_timer,
			SWEETS_CURSOR_DEFAULT_DEBOUNCE_MS);
	} else {
		wlr_cursor_set_xcursor(
			seat->cursor, seat->xcursor_manager, "default");
	}
}

static int cursor_default_timeout(void *data) {
	struct sweets_seat *seat = data;
	if (seat->drag.active || seat->cursor_hidden ||
		seat->grab.mode != SWEETS_GRAB_NONE) {
		return 0;
	}
	sweets_trace_cursor("debounce timer fired -> default");
	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, "default");
	return 0;
}

void sweets_cursor_cancel_pending_default(struct sweets_seat *seat) {
	cancel_pending_default(seat);
}

static void show_cursor(struct sweets_seat *seat) {
	if (!seat->cursor_hidden) {
		return;
	}
	set_default_now(seat);
	seat->cursor_hidden = false;
}

static void hide_after_follow(struct sweets_seat *seat) {
	if (seat->compositor->config->pointer_hide_when_following) {
		wlr_cursor_unset_image(seat->cursor);
		seat->cursor_hidden = true;
	} else {
		show_cursor(seat);
	}
}

static struct sweets_view *node_view(struct wlr_scene_node *node) {
	for (struct wlr_scene_tree *tree = node->parent; tree != NULL;
		tree = tree->node.parent) {
		if (tree->node.data != NULL) {
			return tree->node.data;
		}
	}
	return NULL;
}

static bool keyboard_layer_focused(struct sweets_seat *seat) {
	struct wlr_surface *focused =
		seat->wlr_seat->keyboard_state.focused_surface;
	return focused != NULL &&
	       wlr_layer_surface_v1_try_from_wlr_surface(focused) != NULL;
}

static void focus_follows_mouse(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (view == NULL || keyboard_layer_focused(seat)) {
		return;
	}
	// Hovering a window that does not want focus must not steal it
	if (!sweets_view_accepts_auto_focus(view)) {
		return;
	}
	sweets_view_focus(view);
}

static bool close_candidate_click(
	struct sweets_view *view, double sx, double sy) {
	if (view == NULL || view->workspace == NULL || view->floating ||
		view->minimized || view->mode != SWEETS_VIEW_NORMAL ||
		!sweets_workspace_is_visible(view->workspace)) {
		return false;
	}
	if (sy < 0.0 || sy > SWEETS_CSD_CLOSE_TOP_BAND) {
		return false;
	}
	struct wlr_box geo = sweets_view_geometry(view);
	if (geo.width <= 0) {
		return false;
	}
	return sx <= SWEETS_CSD_CLOSE_EDGE_BAND ||
	       sx >= (double)geo.width - SWEETS_CSD_CLOSE_EDGE_BAND;
}

static void collect_visible_bounds(
	struct wlr_scene_buffer *buffer, int sx, int sy, void *data) {
	(void)sx;
	(void)sy;
	struct visible_bounds *bounds = data;
	if (node_view(&buffer->node) != bounds->view) {
		return;
	}
	struct wlr_scene_surface *scene_surface =
		wlr_scene_surface_try_from_buffer(buffer);
	if (scene_surface == NULL || scene_surface->surface == NULL) {
		return;
	}
	int width = buffer->dst_width > 0
			    ? buffer->dst_width
			    : scene_surface->surface->current.width;
	int height = buffer->dst_height > 0
			     ? buffer->dst_height
			     : scene_surface->surface->current.height;
	if (width <= 0 || height <= 0) {
		return;
	}
	int lx, ly;
	if (!wlr_scene_node_coords(&buffer->node, &lx, &ly)) {
		return;
	}
	if (!bounds->found) {
		bounds->min_x = lx;
		bounds->min_y = ly;
		bounds->max_x = lx + width;
		bounds->max_y = ly + height;
		bounds->found = true;
		return;
	}
	if (lx < bounds->min_x) {
		bounds->min_x = lx;
	}
	if (ly < bounds->min_y) {
		bounds->min_y = ly;
	}
	if (lx + width > bounds->max_x) {
		bounds->max_x = lx + width;
	}
	if (ly + height > bounds->max_y) {
		bounds->max_y = ly + height;
	}
}

static void process_cursor_motion(struct sweets_seat *seat, uint32_t time,
	bool focus_hovered_view, bool debounce_default) {
	double sx, sy;
	struct wlr_surface *surface = NULL;
	struct sweets_view *view = sweets_view_at(seat->compositor,
		seat->cursor->x, seat->cursor->y, &surface, &sx, &sy);
	if (sweets_special_workspace_visible(seat->compositor) &&
		(view == NULL || !sweets_special_workspace_contains(view)) &&
		!sweets_layer_surface_is_overlay(surface)) {
		surface = NULL;
	}
	if (surface == NULL) {
		sweets_trace_cursor("motion: surface=NULL debounce=%d drag=%d "
				    "hidden=%d",
			debounce_default, seat->drag.active,
			seat->cursor_hidden);
		if (!seat->drag.active && !seat->cursor_hidden) {
			if (debounce_default) {
				arm_default_soon(seat);
			} else {
				set_default_now(seat);
			}
		}
		wlr_seat_pointer_clear_focus(seat->wlr_seat);
		sweets_pointer_constraints_update_focus(seat);
		return;
	}
	bool changed = surface != seat->wlr_seat->pointer_state.focused_surface;
	sweets_trace_cursor("motion: surface=%p changed=%d debounce=%d",
		(void *)surface, changed, debounce_default);
	if (!seat->drag.active && !seat->cursor_hidden && changed) {
		if (debounce_default) {
			arm_default_soon(seat);
		} else {
			set_default_now(seat);
		}
	}
	wlr_seat_pointer_notify_enter(seat->wlr_seat, surface, sx, sy);
	sweets_pointer_constraints_update_focus(seat);
	wlr_seat_pointer_notify_motion(seat->wlr_seat, time, sx, sy);
	// Keyboard focus must not change mid-drag (focus enter is suppressed)
	if (focus_hovered_view && !seat->drag.active) {
		focus_follows_mouse(seat, view);
	}
}

static void cursor_handle_motion(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_motion);
	struct wlr_pointer_motion_event *event = data;
	sweets_idle_notify_activity(seat);
	show_cursor(seat);
	double dx = event->delta_x;
	double dy = event->delta_y;
	if (seat->grab.mode == SWEETS_GRAB_NONE &&
		sweets_pointer_constraints_motion(seat, event->pointer,
			event->time_msec, &dx, &dy, event->unaccel_dx,
			event->unaccel_dy)) {
		return;
	}
	wlr_cursor_move(seat->cursor, &event->pointer->base, dx, dy);
	sweets_output_activate_at_cursor(seat->compositor);
	sweets_drag_icons_move(seat, seat->cursor->x, seat->cursor->y);
	if (sweets_grab_process_motion(seat, event->time_msec)) {
		return;
	}
	process_cursor_motion(seat, event->time_msec, true, false);
}

static void cursor_handle_motion_absolute(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_motion_absolute);
	struct wlr_pointer_motion_absolute_event *event = data;
	sweets_idle_notify_activity(seat);
	show_cursor(seat);
	double lx, ly;
	wlr_cursor_absolute_to_layout_coords(seat->cursor,
		&event->pointer->base, event->x, event->y, &lx, &ly);
	if (seat->grab.mode == SWEETS_GRAB_NONE &&
		sweets_pointer_constraints_absolute(
			seat, event->pointer, &lx, &ly)) {
		return;
	}
	wlr_cursor_warp_closest(seat->cursor, &event->pointer->base, lx, ly);
	sweets_output_activate_at_cursor(seat->compositor);
	sweets_drag_icons_move(seat, seat->cursor->x, seat->cursor->y);
	if (sweets_grab_process_motion(seat, event->time_msec)) {
		return;
	}
	process_cursor_motion(seat, event->time_msec, true, false);
}

static struct sweets_view *tabbar_view_at_cursor(struct sweets_seat *seat) {
	struct sweets_output *output;
	wl_list_for_each (output, &seat->compositor->outputs, link) {
		struct sweets_workspace *ws =
			&output->workspaces[output->active_workspace];
		struct sweets_view *tab = sweets_tabbar_view_at(
			ws, seat->cursor->x, seat->cursor->y);
		if (tab != NULL) {
			return tab;
		}
	}
	return NULL;
}

static void cursor_handle_button(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_button);
	struct wlr_pointer_button_event *event = data;
	struct sweets_compositor *compositor = seat->compositor;
	sweets_idle_notify_activity(seat);
	show_cursor(seat);
	sweets_output_activate_at_cursor(compositor);

	// Consume the release that ends an interactive grab
	if (event->state == WL_POINTER_BUTTON_STATE_RELEASED &&
		seat->grab.mode != SWEETS_GRAB_NONE) {
		sweets_grab_end(seat);
		// Drop the drag cursor and clear focus
		wlr_cursor_set_xcursor(
			seat->cursor, seat->xcursor_manager, "default");
		wlr_seat_pointer_clear_focus(seat->wlr_seat);
		process_cursor_motion(seat, event->time_msec, false, false);
		return;
	}

	if (event->state == WL_POINTER_BUTTON_STATE_PRESSED) {
		double sx, sy;
		struct wlr_surface *surface = NULL;
		struct sweets_view *view = sweets_view_at(compositor,
			seat->cursor->x, seat->cursor->y, &surface, &sx, &sy);
		if (sweets_special_workspace_visible(compositor) &&
			(view == NULL ||
				!sweets_special_workspace_contains(view)) &&
			!sweets_layer_surface_is_overlay(surface)) {
			return;
		}

		uint32_t mod = compositor->config->mod_key;
		struct wlr_keyboard *keyboard =
			wlr_seat_get_keyboard(seat->wlr_seat);
		uint32_t mods =
			keyboard ? wlr_keyboard_get_modifiers(keyboard) : 0;

		// MOD+drag: move (left) or resize (right), not forwarded
		if (view != NULL && mod != 0 && (mods & mod) == mod) {
			if (event->button == BTN_LEFT) {
				sweets_grab_begin_move(seat, view);
				return;
			}
			if (event->button == BTN_RIGHT) {
				sweets_grab_begin_resize(
					seat, view, WLR_EDGE_NONE);
				return;
			}
		}

		// Click the tab strip: left focuses, middle closes
		if (view == NULL) {
			struct sweets_view *tab = tabbar_view_at_cursor(seat);
			if (tab != NULL) {
				if (event->button == BTN_LEFT) {
					sweets_view_focus(tab);
				} else if (event->button == BTN_MIDDLE) {
					sweets_view_close(tab);
				}
				return;
			}
		}

		if (view == NULL) {
			sweets_layer_focus_on_click(compositor, surface);
		}

		if (event->button == BTN_LEFT &&
			close_candidate_click(view, sx, sy)) {
			sweets_view_prepare_close_snapshot(view);
		}

		// Plain press: click-to-focus
		sweets_view_focus(view);
	}

	wlr_seat_pointer_notify_button(
		seat->wlr_seat, event->time_msec, event->button, event->state);
}

static void cursor_handle_axis(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat = wl_container_of(listener, seat, cursor_axis);
	struct wlr_pointer_axis_event *event = data;
	sweets_idle_notify_activity(seat);
	show_cursor(seat);
	sweets_output_activate_at_cursor(seat->compositor);

	struct sweets_view *tab =
		event->delta_discrete != 0 &&
				event->orientation ==
					WL_POINTER_AXIS_VERTICAL_SCROLL
			? tabbar_view_at_cursor(seat)
			: NULL;
	if (tab != NULL && tab->group != NULL) {
		sweets_group_cycle(
			tab->group, event->delta_discrete > 0 ? +1 : -1);
		return;
	}

	wlr_seat_pointer_notify_axis(seat->wlr_seat, event->time_msec,
		event->orientation, event->delta, event->delta_discrete,
		event->source, event->relative_direction);
}

static void cursor_handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_frame);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
}

void sweets_cursor_refresh_focus(struct sweets_seat *seat) {
	if (seat == NULL || seat->cursor == NULL) {
		return;
	}
	process_cursor_motion(seat, 0, false, true);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
}

void sweets_cursor_warp_to_output_center(
	struct sweets_seat *seat, struct sweets_output *output) {
	if (seat == NULL || seat->cursor == NULL || output == NULL) {
		return;
	}
	struct wlr_box box;
	wlr_output_layout_get_box(
		seat->compositor->output_layout, output->wlr_output, &box);
	if (box.width <= 0 || box.height <= 0) {
		return;
	}
	double x = box.x + box.width / 2.0;
	double y = box.y + box.height / 2.0;
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	process_cursor_motion(seat, 0, false, true);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
	hide_after_follow(seat);
}

static bool view_effective_box(struct sweets_view *view, struct wlr_box *box) {
	int x = view->scene_tree->node.x;
	int y = view->scene_tree->node.y;
	if (view->slide_animating) {
		x = view->slide_base_x;
		y = view->slide_base_y;
	}
	int width;
	int height;
	if (view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		width = geo.width;
		height = geo.height;
	} else {
		int border = sweets_border_width(view);
		if (view->pending_dirty || view->txn_member) {
			x = view->pending_x;
			y = view->pending_y;
			width = view->pending_w + 2 * border;
			height = view->pending_h + 2 * border;
		} else {
			width = view->tile_w + 2 * border;
			height = view->tile_h + 2 * border;
		}
	}
	if (width <= 0 || height <= 0) {
		return false;
	}
	box->x = x;
	box->y = y;
	box->width = width;
	box->height = height;
	return true;
}

void sweets_cursor_warp_to_view_center(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}
	if (!wlr_cursor_warp(seat->cursor, NULL, box.x + box.width / 2.0,
		    box.y + box.height / 2.0)) {
		return;
	}
	process_cursor_motion(seat, 0, false, true);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
	hide_after_follow(seat);
}

bool sweets_cursor_view_offset(struct sweets_seat *seat,
	struct sweets_view *view, double *dx, double *dy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL) {
		return false;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		return false;
	}
	double rx = seat->cursor->x - box.x;
	double ry = seat->cursor->y - box.y;
	// Only meaningful when the pointer is actually over the view
	if (rx < 0 || ry < 0 || rx >= box.width || ry >= box.height) {
		return false;
	}
	*dx = rx;
	*dy = ry;
	return true;
}

void sweets_cursor_warp_to_view_offset(struct sweets_seat *seat,
	struct sweets_view *view, double dx, double dy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}
	// Clamp into the view in case it changed size while hidden
	double x = box.x + dx;
	double y = box.y + dy;
	double max_x = box.x + box.width - 1;
	double max_y = box.y + box.height - 1;
	x = x < box.x ? box.x : (x > max_x ? max_x : x);
	y = y < box.y ? box.y : (y > max_y ? max_y : y);
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	process_cursor_motion(seat, 0, false, true);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
	hide_after_follow(seat);
}

bool sweets_cursor_view_fraction(struct sweets_seat *seat,
	struct sweets_view *view, double *fx, double *fy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL) {
		return false;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		return false;
	}
	double rx = seat->cursor->x - box.x;
	double ry = seat->cursor->y - box.y;
	// Only meaningful when the pointer is actually over the view
	if (rx < 0 || ry < 0 || rx >= box.width || ry >= box.height) {
		return false;
	}
	*fx = rx / box.width;
	*fy = ry / box.height;
	return true;
}

void sweets_cursor_warp_to_view_fraction(struct sweets_seat *seat,
	struct sweets_view *view, double fx, double fy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}
	// Map the fraction onto the new box, then clamp inside it
	double x = box.x + fx * box.width;
	double y = box.y + fy * box.height;
	double max_x = box.x + box.width - 1;
	double max_y = box.y + box.height - 1;
	x = x < box.x ? box.x : (x > max_x ? max_x : x);
	y = y < box.y ? box.y : (y > max_y ? max_y : y);
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	process_cursor_motion(seat, 0, false, true);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
	hide_after_follow(seat);
}

void sweets_cursor_warp_to_view_visible_center(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}

	struct visible_bounds bounds = {
		.view = view,
		.min_x = INT_MAX,
		.min_y = INT_MAX,
		.max_x = INT_MIN,
		.max_y = INT_MIN,
	};
	wlr_scene_node_for_each_buffer(
		&view->surface_tree->node, collect_visible_bounds, &bounds);
	if (!bounds.found || bounds.max_x <= bounds.min_x ||
		bounds.max_y <= bounds.min_y) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}

	double x = bounds.min_x + (bounds.max_x - bounds.min_x) / 2.0;
	double y = bounds.min_y + (bounds.max_y - bounds.min_y) / 2.0;
	double sx, sy;
	struct wlr_surface *surface = NULL;
	if (sweets_view_at(seat->compositor, x, y, &surface, &sx, &sy) !=
		view) {
		return;
	}
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	process_cursor_motion(seat, 0, false, true);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
	hide_after_follow(seat);
}

static void export_cursor_env(const struct sweets_config *config) {
	char size[16];
	snprintf(size, sizeof(size), "%d", config->cursor_size);
	setenv("XCURSOR_SIZE", size, true);
	if (config->cursor_theme != NULL) {
		setenv("XCURSOR_THEME", config->cursor_theme, true);
	}
}

bool sweets_cursor_init(struct sweets_seat *seat) {
	seat->cursor = wlr_cursor_create();
	if (seat->cursor == NULL) {
		wlr_log(WLR_ERROR, "failed to create cursor");
		return false;
	}
	wlr_cursor_attach_output_layout(
		seat->cursor, seat->compositor->output_layout);

	const struct sweets_config *config = seat->compositor->config;
	export_cursor_env(config);
	seat->xcursor_manager = wlr_xcursor_manager_create(
		config->cursor_theme, config->cursor_size);
	if (seat->xcursor_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create xcursor manager");
		wlr_cursor_destroy(seat->cursor);
		seat->cursor = NULL;
		return false;
	}

	seat->cursor_motion.notify = cursor_handle_motion;
	wl_signal_add(&seat->cursor->events.motion, &seat->cursor_motion);
	seat->cursor_motion_absolute.notify = cursor_handle_motion_absolute;
	wl_signal_add(&seat->cursor->events.motion_absolute,
		&seat->cursor_motion_absolute);
	seat->cursor_button.notify = cursor_handle_button;
	wl_signal_add(&seat->cursor->events.button, &seat->cursor_button);
	seat->cursor_axis.notify = cursor_handle_axis;
	wl_signal_add(&seat->cursor->events.axis, &seat->cursor_axis);
	seat->cursor_frame.notify = cursor_handle_frame;
	wl_signal_add(&seat->cursor->events.frame, &seat->cursor_frame);

	seat->cursor_default_timer = wl_event_loop_add_timer(
		seat->compositor->event_loop, cursor_default_timeout, seat);

	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, "default");

	return true;
}

void sweets_cursor_finish(struct sweets_seat *seat) {
	wl_list_remove(&seat->cursor_motion.link);
	wl_list_remove(&seat->cursor_motion_absolute.link);
	wl_list_remove(&seat->cursor_button.link);
	wl_list_remove(&seat->cursor_axis.link);
	wl_list_remove(&seat->cursor_frame.link);

	if (seat->cursor_default_timer != NULL) {
		wl_event_source_remove(seat->cursor_default_timer);
		seat->cursor_default_timer = NULL;
	}

	wlr_xcursor_manager_destroy(seat->xcursor_manager);
	wlr_cursor_destroy(seat->cursor);
}

void sweets_cursor_apply_config(struct sweets_compositor *compositor) {
	struct sweets_seat *seat = compositor->seat;
	if (seat == NULL || seat->cursor == NULL) {
		return;
	}
	const struct sweets_config *config = compositor->config;
	export_cursor_env(config);
	struct wlr_xcursor_manager *manager = wlr_xcursor_manager_create(
		config->cursor_theme, config->cursor_size);
	if (manager == NULL) {
		wlr_log(WLR_ERROR,
			"failed to recreate xcursor manager; keeping current");
		return;
	}
	wlr_xcursor_manager_destroy(seat->xcursor_manager);
	seat->xcursor_manager = manager;

	// Refresh the visible cursor so the new size/theme takes effect at once
	if (!seat->cursor_hidden) {
		wlr_cursor_set_xcursor(
			seat->cursor, seat->xcursor_manager, "default");
	}
}
