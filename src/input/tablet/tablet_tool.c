#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_tablet_tool.h>
#include <wlr/types/wlr_tablet_v2.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "shell/view/view.h"

static void tablet_tool_destroy(struct sweets_tablet_tool *tool) {
	if (tool->tool_v2->focused_surface != NULL) {
		wlr_tablet_v2_tablet_tool_notify_proximity_out(tool->tool_v2);
		sweets_tablet_pads_set_surface(tool->tablet, NULL);
	}
	if (tool->wlr_tool->data == tool) {
		tool->wlr_tool->data = NULL;
	}
	wl_list_remove(&tool->set_cursor.link);
	wl_list_remove(&tool->destroy.link);
	wl_list_remove(&tool->link);
	free(tool);
}

static void handle_tool_destroy(struct wl_listener *listener, void *data) {
	struct sweets_tablet_tool *tool =
		wl_container_of(listener, tool, destroy);
	tablet_tool_destroy(tool);
}

static void handle_set_cursor(struct wl_listener *listener, void *data) {
	struct sweets_tablet_tool *tool =
		wl_container_of(listener, tool, set_cursor);
	struct wlr_tablet_v2_event_cursor *event = data;
	struct sweets_seat *seat = tool->tablet->seat;
	struct wlr_surface *surface = tool->tool_v2->focused_surface;
	if (seat->cursor_hidden || surface == NULL ||
		event->seat_client == NULL ||
		wl_resource_get_client(surface->resource) !=
			event->seat_client->client) {
		return;
	}
	wlr_cursor_set_surface(seat->cursor, event->surface, event->hotspot_x,
		event->hotspot_y);
}

struct sweets_tablet_tool *sweets_tablet_tool_get(
	struct sweets_tablet *tablet, struct wlr_tablet_tool *wlr_tool) {
	if (wlr_tool == NULL) {
		return NULL;
	}
	struct sweets_tablet_tool *tool;
	wl_list_for_each (tool, &tablet->tools, link) {
		if (tool->wlr_tool == wlr_tool) {
			return tool;
		}
	}

	tool = calloc(1, sizeof(*tool));
	if (tool == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate tablet tool");
		return NULL;
	}
	tool->tablet = tablet;
	tool->wlr_tool = wlr_tool;
	tool->tool_v2 =
		wlr_tablet_tool_create(tablet->seat->compositor->tablet_manager,
			tablet->seat->wlr_seat, wlr_tool);
	if (tool->tool_v2 == NULL) {
		wlr_log(WLR_ERROR, "failed to create tablet-v2 tool");
		free(tool);
		return NULL;
	}
	tool->set_cursor.notify = handle_set_cursor;
	wl_signal_add(&tool->tool_v2->events.set_cursor, &tool->set_cursor);
	tool->destroy.notify = handle_tool_destroy;
	wl_signal_add(&wlr_tool->events.destroy, &tool->destroy);
	wlr_tool->data = tool;
	wl_list_insert(&tablet->tools, &tool->link);
	wlr_log(WLR_INFO, "new tablet tool for %s", tablet->device->name);
	return tool;
}

void sweets_tablet_tools_destroy(struct sweets_tablet *tablet) {
	struct sweets_tablet_tool *tool, *tmp;
	wl_list_for_each_safe (tool, tmp, &tablet->tools, link) {
		tablet_tool_destroy(tool);
	}
}

bool sweets_tablet_tool_motion(struct sweets_tablet_tool *tool,
	struct wlr_surface *surface, double sx, double sy,
	struct sweets_view *view) {
	struct wlr_tablet_v2_tablet_tool *tool_v2 = tool->tool_v2;
	if (wlr_tablet_tool_v2_has_implicit_grab(tool_v2)) {
		wlr_tablet_v2_tablet_tool_notify_motion(tool_v2, sx, sy);
		return true;
	}
	if (surface == NULL || !wlr_surface_accepts_tablet_v2(
				       surface, tool->tablet->tablet_v2)) {
		sweets_tablet_tool_proximity_out(tool);
		return false;
	}
	if (tool_v2->focused_surface != surface) {
		if (tool_v2->focused_surface != NULL) {
			wlr_tablet_v2_tablet_tool_notify_proximity_out(tool_v2);
		}
		wlr_tablet_v2_tablet_tool_notify_proximity_in(
			tool_v2, tool->tablet->tablet_v2, surface);
		sweets_tablet_pads_set_surface(tool->tablet, surface);
		wlr_seat_pointer_clear_focus(tool->tablet->seat->wlr_seat);
	}
	wlr_tablet_v2_tablet_tool_notify_motion(tool_v2, sx, sy);
	sweets_view_focus(view);
	return true;
}

bool sweets_tablet_tool_v2_active(struct sweets_tablet_tool *tool) {
	return tool->tool_v2->focused_surface != NULL ||
	       wlr_tablet_tool_v2_has_implicit_grab(tool->tool_v2);
}

void sweets_tablet_tool_proximity_out(struct sweets_tablet_tool *tool) {
	if (tool->tool_v2->focused_surface != NULL) {
		wlr_tablet_v2_tablet_tool_notify_proximity_out(tool->tool_v2);
		sweets_tablet_pads_set_surface(tool->tablet, NULL);
	}
}

void sweets_tablet_tool_notify_axes(struct sweets_tablet_tool *tool,
	const struct wlr_tablet_tool_axis_event *event) {
	uint32_t axes = event->updated_axes;
	if (axes & WLR_TABLET_TOOL_AXIS_PRESSURE) {
		wlr_tablet_v2_tablet_tool_notify_pressure(
			tool->tool_v2, event->pressure);
	}
	if (axes & WLR_TABLET_TOOL_AXIS_DISTANCE) {
		wlr_tablet_v2_tablet_tool_notify_distance(
			tool->tool_v2, event->distance);
	}
	if (axes &
		(WLR_TABLET_TOOL_AXIS_TILT_X | WLR_TABLET_TOOL_AXIS_TILT_Y)) {
		wlr_tablet_v2_tablet_tool_notify_tilt(
			tool->tool_v2, event->tilt_x, event->tilt_y);
	}
	if (axes & WLR_TABLET_TOOL_AXIS_ROTATION) {
		wlr_tablet_v2_tablet_tool_notify_rotation(
			tool->tool_v2, event->rotation);
	}
	if (axes & WLR_TABLET_TOOL_AXIS_SLIDER) {
		wlr_tablet_v2_tablet_tool_notify_slider(
			tool->tool_v2, event->slider);
	}
	if (axes & WLR_TABLET_TOOL_AXIS_WHEEL) {
		wlr_tablet_v2_tablet_tool_notify_wheel(
			tool->tool_v2, event->wheel_delta, 0);
	}
}

void sweets_tablet_tool_notify_tip(struct sweets_tablet_tool *tool, bool down) {
	if (down) {
		wlr_tablet_v2_tablet_tool_notify_down(tool->tool_v2);
		wlr_tablet_tool_v2_start_implicit_grab(tool->tool_v2);
	} else {
		wlr_tablet_v2_tablet_tool_notify_up(tool->tool_v2);
	}
}

void sweets_tablet_tool_notify_button(
	struct sweets_tablet_tool *tool, uint32_t button, bool pressed) {
	wlr_tablet_v2_tablet_tool_notify_button(tool->tool_v2, button,
		pressed ? ZWP_TABLET_PAD_V2_BUTTON_STATE_PRESSED
			: ZWP_TABLET_PAD_V2_BUTTON_STATE_RELEASED);
}
