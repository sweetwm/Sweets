#include <assert.h>
#include <math.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

static void drag_handle_request_start(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, drag.request_start);
	struct wlr_seat_request_start_drag_event *event = data;

	if (wlr_seat_validate_pointer_grab_serial(
		    seat->wlr_seat, event->origin, event->serial)) {
		wlr_seat_start_pointer_drag(
			seat->wlr_seat, event->drag, event->serial);
		return;
	}

	struct wlr_touch_point *point = NULL;
	if (wlr_seat_validate_touch_grab_serial(
		    seat->wlr_seat, event->origin, event->serial, &point)) {
		wlr_seat_start_touch_drag(
			seat->wlr_seat, event->drag, event->serial, point);
		return;
	}

	wlr_log(WLR_DEBUG, "ignoring drag request: invalid grab serial");
	wlr_data_source_destroy(event->drag->source);
}

static void drag_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, drag.destroy);
	(void)data;
	assert(seat->drag.active);

	seat->drag.active = false;
	wl_list_remove(&seat->drag.destroy.link);
	wlr_scene_node_set_enabled(&seat->drag.icons->node, false);

	struct wlr_surface *focused =
		seat->wlr_seat->keyboard_state.focused_surface;
	if (focused != NULL) {
		sweets_seat_focus_surface(seat, NULL);
		sweets_seat_focus_surface(seat, focused);
	}
	sweets_cursor_refresh_focus(seat);
}

static void drag_handle_start(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat = wl_container_of(listener, seat, drag.start);
	struct wlr_drag *drag = data;
	assert(!seat->drag.active);

	seat->drag.active = true;
	if (drag->icon != NULL) {
		// Cleans itself up on the icon's destroy signal
		if (wlr_scene_drag_icon_create(seat->drag.icons, drag->icon) ==
			NULL) {
			wlr_log(WLR_ERROR, "failed to create drag icon scene");
		} else {
			wlr_scene_node_set_enabled(
				&seat->drag.icons->node, true);
		}
		wlr_scene_node_set_position(&seat->drag.icons->node,
			(int)round(seat->cursor->x),
			(int)round(seat->cursor->y));
		wlr_scene_node_raise_to_top(&seat->drag.icons->node);
	}

	seat->drag.destroy.notify = drag_handle_destroy;
	wl_signal_add(&drag->events.destroy, &seat->drag.destroy);
}

bool sweets_drag_init(struct sweets_seat *seat) {
	// Created on the seat after every other scene tree, so it stays topmost
	seat->drag.icons =
		wlr_scene_tree_create(&seat->compositor->scene->tree);
	if (seat->drag.icons == NULL) {
		wlr_log(WLR_ERROR, "failed to create drag icon scene tree");
		return false;
	}
	wlr_scene_node_set_enabled(&seat->drag.icons->node, false);

	seat->drag.request_start.notify = drag_handle_request_start;
	wl_signal_add(&seat->wlr_seat->events.request_start_drag,
		&seat->drag.request_start);
	seat->drag.start.notify = drag_handle_start;
	wl_signal_add(&seat->wlr_seat->events.start_drag, &seat->drag.start);
	return true;
}

void sweets_drag_finish(struct sweets_seat *seat) {
	if (seat->drag.icons == NULL) {
		return;
	}
	if (seat->drag.active) {
		wl_list_remove(&seat->drag.destroy.link);
		seat->drag.active = false;
	}
	wl_list_remove(&seat->drag.request_start.link);
	wl_list_remove(&seat->drag.start.link);
	wlr_scene_node_destroy(&seat->drag.icons->node);
	seat->drag.icons = NULL;
}

void sweets_drag_icons_move(struct sweets_seat *seat, double x, double y) {
	if (!seat->drag.active) {
		return;
	}
	wlr_scene_node_set_position(
		&seat->drag.icons->node, (int)round(x), (int)round(y));
}
