#include "input/seat/events.h"

#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_cursor_shape_v1.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_primary_selection.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/libinput/config.h"

void sweets_seat_handle_request_set_cursor(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_cursor);
	struct wlr_seat_pointer_request_set_cursor_event *event = data;
	struct wlr_seat_client *focused =
		seat->wlr_seat->pointer_state.focused_client;
	sweets_trace_cursor("client request_set_cursor (surface) focused=%d",
		focused == event->seat_client);
	if (!seat->cursor_hidden && focused == event->seat_client) {
		sweets_cursor_cancel_pending_default(seat);
		wlr_cursor_set_surface(seat->cursor, event->surface,
			event->hotspot_x, event->hotspot_y);
	}
}

void sweets_seat_handle_request_set_shape(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_shape);
	struct wlr_cursor_shape_manager_v1_request_set_shape_event *event =
		data;
	struct wlr_seat_client *focused =
		seat->wlr_seat->pointer_state.focused_client;

	const char *name = wlr_cursor_shape_v1_name(event->shape);
	sweets_trace_cursor(
		"client request_set_shape name=%s grab=%d hidden=%d focused=%d",
		name, seat->grab.mode != SWEETS_GRAB_NONE, seat->cursor_hidden,
		focused == event->seat_client);
	if (seat->grab.mode != SWEETS_GRAB_NONE || seat->cursor_hidden ||
		focused != event->seat_client) {
		return;
	}
	sweets_cursor_cancel_pending_default(seat);
	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, name);
}

void sweets_seat_handle_request_set_selection(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_selection);
	struct wlr_seat_request_set_selection_event *event = data;
	wlr_seat_set_selection(seat->wlr_seat, event->source, event->serial);
}

void sweets_seat_handle_request_set_primary_selection(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_primary_selection);
	struct wlr_seat_request_set_primary_selection_event *event = data;
	wlr_seat_set_primary_selection(
		seat->wlr_seat, event->source, event->serial);
}

void sweets_pointer_destroy(struct sweets_pointer *pointer) {
	wlr_cursor_detach_input_device(pointer->seat->cursor, pointer->device);
	wl_list_remove(&pointer->destroy.link);
	wl_list_remove(&pointer->link);
	free(pointer);
}

static void pointer_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_pointer *pointer =
		wl_container_of(listener, pointer, destroy);
	sweets_pointer_destroy(pointer);
}

static void pointer_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct sweets_pointer *pointer = calloc(1, sizeof(*pointer));
	if (pointer == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate pointer");
		return;
	}
	pointer->seat = seat;
	pointer->device = device;

	wlr_cursor_attach_input_device(seat->cursor, device);
	sweets_libinput_configure_device(seat, device);

	pointer->destroy.notify = pointer_handle_destroy;
	wl_signal_add(&device->events.destroy, &pointer->destroy);
	wl_list_insert(&seat->pointers, &pointer->link);
	wlr_log(WLR_INFO, "new pointer %s", device->name);
}

void sweets_seat_handle_new_input(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat = wl_container_of(listener, seat, new_input);
	struct wlr_input_device *device = data;

	switch (device->type) {
	case WLR_INPUT_DEVICE_KEYBOARD:
		sweets_keyboard_create(seat, device);
		break;
	case WLR_INPUT_DEVICE_POINTER:
		pointer_create(seat, device);
		break;
	case WLR_INPUT_DEVICE_TOUCH:
		sweets_touch_create(seat, device);
		break;
	case WLR_INPUT_DEVICE_TABLET:
		sweets_tablet_create(seat, device);
		break;
	case WLR_INPUT_DEVICE_TABLET_PAD:
		sweets_tablet_pad_create(seat, device);
		break;
	case WLR_INPUT_DEVICE_SWITCH:
		sweets_switch_create(seat, device);
		break;
	default:
		break;
	}

	sweets_seat_update_capabilities(seat);
}
