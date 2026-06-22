#include <linux/input-event-codes.h>
#include <stdlib.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_tablet_tool.h>
#include <wlr/types/wlr_tablet_v2.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "output/output.h"
#include "session/idle.h"
#include "shell/view/view.h"

static void pointer_motion(struct sweets_tablet *tablet, uint32_t time,
	struct wlr_surface *surface, double sx, double sy,
	struct sweets_view *view) {
	struct sweets_seat *seat = tablet->seat;
	if (surface == NULL) {
		wlr_seat_pointer_clear_focus(seat->wlr_seat);
		return;
	}
	wlr_seat_pointer_notify_enter(seat->wlr_seat, surface, sx, sy);
	wlr_seat_pointer_notify_motion(seat->wlr_seat, time, sx, sy);
	sweets_view_focus(view);
}

static bool tablet_position(struct sweets_tablet *tablet,
	struct sweets_tablet_tool *tool, double x, double y, uint32_t time) {
	struct sweets_seat *seat = tablet->seat;
	sweets_idle_notify_activity(seat);
	tool->x = x;
	tool->y = y;
	tool->positioned = true;

	double lx, ly;
	wlr_cursor_absolute_to_layout_coords(
		seat->cursor, tablet->device, x, y, &lx, &ly);
	wlr_cursor_warp_closest(seat->cursor, tablet->device, lx, ly);
	sweets_output_activate_at_cursor(seat->compositor);

	double sx, sy;
	struct wlr_surface *surface = NULL;
	struct sweets_view *view = sweets_view_at(seat->compositor,
		seat->cursor->x, seat->cursor->y, &surface, &sx, &sy);
	if (sweets_tablet_tool_motion(tool, surface, sx, sy, view)) {
		return true;
	}
	pointer_motion(tablet, time, surface, sx, sy, view);
	return false;
}

static void pointer_button(struct sweets_tablet *tablet, uint32_t time,
	uint32_t button, enum wl_pointer_button_state state) {
	struct sweets_seat *seat = tablet->seat;
	sweets_idle_notify_activity(seat);
	sweets_output_activate_at_cursor(seat->compositor);
	if (state == WL_POINTER_BUTTON_STATE_PRESSED) {
		double sx, sy;
		struct wlr_surface *surface = NULL;
		struct sweets_view *view = sweets_view_at(seat->compositor,
			seat->cursor->x, seat->cursor->y, &surface, &sx, &sy);
		uint32_t mod = seat->compositor->config->mod_key;
		struct wlr_keyboard *keyboard =
			wlr_seat_get_keyboard(seat->wlr_seat);
		uint32_t mods = keyboard != NULL
					? wlr_keyboard_get_modifiers(keyboard)
					: 0;
		if (view != NULL && mod != 0 && (mods & mod) == mod &&
			button == BTN_LEFT) {
			sweets_grab_begin_move(seat, view);
			return;
		}
		sweets_view_focus(view);
	}
	wlr_seat_pointer_notify_button(seat->wlr_seat, time, button, state);
}

static void handle_axis(struct wl_listener *listener, void *data) {
	struct sweets_tablet *tablet = wl_container_of(listener, tablet, axis);
	struct wlr_tablet_tool_axis_event *event = data;
	struct sweets_tablet_tool *tool =
		sweets_tablet_tool_get(tablet, event->tool);
	if (tool == NULL) {
		return;
	}
	sweets_idle_notify_activity(tablet->seat);
	bool v2 = sweets_tablet_tool_v2_active(tool);
	if (event->updated_axes &
		(WLR_TABLET_TOOL_AXIS_X | WLR_TABLET_TOOL_AXIS_Y)) {
		v2 = tablet_position(
			tablet, tool, event->x, event->y, event->time_msec);
	}
	if (v2) {
		sweets_tablet_tool_notify_axes(tool, event);
	}
}

static void handle_proximity(struct wl_listener *listener, void *data) {
	struct sweets_tablet *tablet =
		wl_container_of(listener, tablet, proximity);
	struct wlr_tablet_tool_proximity_event *event = data;
	struct sweets_tablet_tool *tool =
		sweets_tablet_tool_get(tablet, event->tool);
	if (tool == NULL) {
		return;
	}
	sweets_idle_notify_activity(tablet->seat);
	if (event->state == WLR_TABLET_TOOL_PROXIMITY_IN) {
		tablet_position(
			tablet, tool, event->x, event->y, event->time_msec);
	} else {
		sweets_tablet_tool_proximity_out(tool);
	}
}

static void handle_tip(struct wl_listener *listener, void *data) {
	struct sweets_tablet *tablet = wl_container_of(listener, tablet, tip);
	struct wlr_tablet_tool_tip_event *event = data;
	struct sweets_tablet_tool *tool =
		sweets_tablet_tool_get(tablet, event->tool);
	if (tool == NULL) {
		return;
	}
	bool v2 = tablet_position(
		tablet, tool, event->x, event->y, event->time_msec);
	if (v2) {
		sweets_tablet_tool_notify_tip(
			tool, event->state == WLR_TABLET_TOOL_TIP_DOWN);
		return;
	}
	pointer_button(tablet, event->time_msec, BTN_LEFT,
		event->state == WLR_TABLET_TOOL_TIP_DOWN
			? WL_POINTER_BUTTON_STATE_PRESSED
			: WL_POINTER_BUTTON_STATE_RELEASED);
}

static void handle_button(struct wl_listener *listener, void *data) {
	struct sweets_tablet *tablet =
		wl_container_of(listener, tablet, button);
	struct wlr_tablet_tool_button_event *event = data;
	struct sweets_tablet_tool *tool =
		sweets_tablet_tool_get(tablet, event->tool);
	if (tool == NULL) {
		return;
	}
	sweets_idle_notify_activity(tablet->seat);
	if (sweets_tablet_tool_v2_active(tool)) {
		sweets_tablet_tool_notify_button(tool, event->button,
			event->state == WLR_BUTTON_PRESSED);
		return;
	}
	pointer_button(tablet, event->time_msec, event->button,
		event->state == WLR_BUTTON_PRESSED
			? WL_POINTER_BUTTON_STATE_PRESSED
			: WL_POINTER_BUTTON_STATE_RELEASED);
}

void sweets_tablet_destroy(struct sweets_tablet *tablet) {
	sweets_tablet_pads_detach_tablet(tablet);
	sweets_tablet_tools_destroy(tablet);
	wlr_cursor_detach_input_device(tablet->seat->cursor, tablet->device);
	wl_list_remove(&tablet->axis.link);
	wl_list_remove(&tablet->proximity.link);
	wl_list_remove(&tablet->tip.link);
	wl_list_remove(&tablet->button.link);
	wl_list_remove(&tablet->destroy.link);
	wl_list_remove(&tablet->link);
	free(tablet);
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_tablet *tablet =
		wl_container_of(listener, tablet, destroy);
	sweets_tablet_destroy(tablet);
}

void sweets_tablet_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct sweets_tablet *tablet = calloc(1, sizeof(*tablet));
	if (tablet == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate tablet input");
		return;
	}
	tablet->seat = seat;
	tablet->device = device;
	tablet->tablet_v2 = wlr_tablet_create(
		seat->compositor->tablet_manager, seat->wlr_seat, device);
	if (tablet->tablet_v2 == NULL) {
		wlr_log(WLR_ERROR, "failed to create tablet-v2 device");
		free(tablet);
		return;
	}
	wl_list_init(&tablet->tools);
	struct wlr_tablet *wlr_tablet = wlr_tablet_from_input_device(device);
	wlr_cursor_attach_input_device(seat->cursor, device);
	tablet->axis.notify = handle_axis;
	wl_signal_add(&wlr_tablet->events.axis, &tablet->axis);
	tablet->proximity.notify = handle_proximity;
	wl_signal_add(&wlr_tablet->events.proximity, &tablet->proximity);
	tablet->tip.notify = handle_tip;
	wl_signal_add(&wlr_tablet->events.tip, &tablet->tip);
	tablet->button.notify = handle_button;
	wl_signal_add(&wlr_tablet->events.button, &tablet->button);
	tablet->destroy.notify = handle_destroy;
	wl_signal_add(&device->events.destroy, &tablet->destroy);
	wl_list_insert(&seat->tablets, &tablet->link);
	sweets_tablet_pads_attach_tablet(tablet);
	wlr_log(WLR_INFO, "new tablet input %s", device->name);
}
