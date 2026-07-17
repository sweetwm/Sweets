#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_cursor_shape_v1.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_primary_selection.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "input/libinput/config.h"
#include "input/protocols/ime.h"
#include "input/seat/gestures.h"
#include "session/lock.h"

#define SWEETS_SEAT_NAME "seat0"

void sweets_seat_update_capabilities(struct sweets_seat *seat) {
	uint32_t caps = 0;
	if (!wl_list_empty(&seat->keyboards)) {
		caps |= WL_SEAT_CAPABILITY_KEYBOARD;
	}
	if (!wl_list_empty(&seat->touches)) {
		caps |= WL_SEAT_CAPABILITY_TOUCH;
	}
	// Always advertise pointer capability
	caps |= WL_SEAT_CAPABILITY_POINTER;
	wlr_seat_set_capabilities(seat->wlr_seat, caps);
}

void sweets_seat_focus_surface(
	struct sweets_seat *seat, struct wlr_surface *surface) {
	if (sweets_session_lock_active(seat->compositor)) {
		return;
	}
	struct wlr_seat *wlr_seat = seat->wlr_seat;
	if (surface == NULL) {
		wlr_seat_keyboard_notify_clear_focus(wlr_seat);
		sweets_ime_set_focus(seat, NULL);
		return;
	}
	struct wlr_keyboard *keyboard = wlr_seat_get_keyboard(wlr_seat);
	if (keyboard != NULL) {
		wlr_seat_keyboard_notify_enter(wlr_seat, surface,
			keyboard->keycodes, keyboard->num_keycodes,
			&keyboard->modifiers);
	} else {
		wlr_seat_keyboard_notify_enter(
			wlr_seat, surface, NULL, 0, NULL);
	}
	sweets_ime_set_focus(seat, surface);
}

// A client requested to set the cursor image
static void seat_handle_request_set_cursor(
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

static void seat_handle_request_set_shape(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_shape);
	struct wlr_cursor_shape_manager_v1_request_set_shape_event *event =
		data;
	struct wlr_seat_client *focused =
		seat->wlr_seat->pointer_state.focused_client;

	const char *name = wlr_cursor_shape_v1_name(event->shape);
	sweets_trace_cursor(
		"client request_set_shape name=%s grab=%d hidden=%d "
		"focused=%d",
		name, seat->grab.mode != SWEETS_GRAB_NONE, seat->cursor_hidden,
		focused == event->seat_client);
	if (seat->grab.mode != SWEETS_GRAB_NONE) {
		return;
	}
	if (seat->cursor_hidden || focused != event->seat_client) {
		return;
	}
	sweets_cursor_cancel_pending_default(seat);
	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, name);
}

static void seat_handle_request_set_selection(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_selection);
	struct wlr_seat_request_set_selection_event *event = data;
	wlr_seat_set_selection(seat->wlr_seat, event->source, event->serial);
}

static void seat_handle_request_set_primary_selection(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_primary_selection);
	struct wlr_seat_request_set_primary_selection_event *event = data;
	wlr_seat_set_primary_selection(
		seat->wlr_seat, event->source, event->serial);
}

static void pointer_destroy(struct sweets_pointer *pointer) {
	wlr_cursor_detach_input_device(pointer->seat->cursor, pointer->device);
	wl_list_remove(&pointer->destroy.link);
	wl_list_remove(&pointer->link);
	free(pointer);
}

static void pointer_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_pointer *pointer =
		wl_container_of(listener, pointer, destroy);
	pointer_destroy(pointer);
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

static void seat_handle_new_input(struct wl_listener *listener, void *data) {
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
		// TODO: tablet pad devices
		break;
	}

	sweets_seat_update_capabilities(seat);
}

struct sweets_seat *sweets_seat_create(struct sweets_compositor *compositor) {
	struct sweets_seat *seat = calloc(1, sizeof(*seat));
	if (seat == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate seat");
		return NULL;
	}
	seat->compositor = compositor;
	wl_list_init(&seat->keyboards);
	wl_list_init(&seat->pointers);
	wl_list_init(&seat->touches);
	wl_list_init(&seat->touch_points);
	wl_list_init(&seat->tablets);
	wl_list_init(&seat->tablet_pads);
	wl_list_init(&seat->switches);
	wl_list_init(&seat->shortcuts_inhibitors);
	wl_list_init(&seat->pointer_constraints);

	seat->wlr_seat =
		wlr_seat_create(compositor->wl_display, SWEETS_SEAT_NAME);
	if (seat->wlr_seat == NULL) {
		wlr_log(WLR_ERROR, "failed to create wlr_seat");
		free(seat);
		return NULL;
	}
	seat->wlr_seat->data = seat;
	if (!sweets_keybindings_init(seat)) {
		wlr_seat_destroy(seat->wlr_seat);
		free(seat);
		return NULL;
	}

	if (!sweets_cursor_init(seat)) {
		sweets_keybindings_finish(seat);
		wlr_seat_destroy(seat->wlr_seat);
		free(seat);
		return NULL;
	}

	if (!sweets_gestures_init(seat)) {
		wlr_log(WLR_ERROR, "pointer gestures disabled");
	}

	seat->new_input.notify = seat_handle_new_input;
	wl_signal_add(&compositor->backend->events.new_input, &seat->new_input);

	seat->request_set_cursor.notify = seat_handle_request_set_cursor;
	wl_signal_add(&seat->wlr_seat->events.request_set_cursor,
		&seat->request_set_cursor);

	struct wlr_cursor_shape_manager_v1 *cursor_shape =
		wlr_cursor_shape_manager_v1_create(compositor->wl_display, 1);
	if (cursor_shape == NULL) {
		wlr_log(WLR_ERROR, "failed to create cursor_shape manager");
		wl_list_remove(&seat->request_set_cursor.link);
		wl_list_remove(&seat->new_input.link);
		sweets_cursor_finish(seat);
		sweets_keybindings_finish(seat);
		wlr_seat_destroy(seat->wlr_seat);
		free(seat);
		return NULL;
	}
	seat->request_set_shape.notify = seat_handle_request_set_shape;
	wl_signal_add(&cursor_shape->events.request_set_shape,
		&seat->request_set_shape);

	seat->request_set_selection.notify = seat_handle_request_set_selection;
	wl_signal_add(&seat->wlr_seat->events.request_set_selection,
		&seat->request_set_selection);
	seat->request_set_primary_selection.notify =
		seat_handle_request_set_primary_selection;
	wl_signal_add(&seat->wlr_seat->events.request_set_primary_selection,
		&seat->request_set_primary_selection);

	if (!sweets_drag_init(seat)) {
		wl_list_remove(&seat->request_set_primary_selection.link);
		wl_list_remove(&seat->request_set_selection.link);
		wl_list_remove(&seat->request_set_shape.link);
		wl_list_remove(&seat->request_set_cursor.link);
		wl_list_remove(&seat->new_input.link);
		sweets_gestures_finish(seat);
		sweets_cursor_finish(seat);
		sweets_keybindings_finish(seat);
		wlr_seat_destroy(seat->wlr_seat);
		free(seat);
		return NULL;
	}

	sweets_seat_update_capabilities(seat);
	return seat;
}

void sweets_seat_destroy(struct sweets_seat *seat) {
	if (seat == NULL) {
		return;
	}

	struct sweets_keyboard *keyboard, *tmp;
	wl_list_for_each_safe (keyboard, tmp, &seat->keyboards, link) {
		sweets_keyboard_destroy(keyboard);
	}
	struct sweets_pointer *pointer, *pointer_tmp;
	wl_list_for_each_safe (pointer, pointer_tmp, &seat->pointers, link) {
		pointer_destroy(pointer);
	}
	struct sweets_touch *touch, *touch_tmp;
	wl_list_for_each_safe (touch, touch_tmp, &seat->touches, link) {
		sweets_touch_destroy(touch);
	}
	struct sweets_tablet *tablet, *tablet_tmp;
	wl_list_for_each_safe (tablet, tablet_tmp, &seat->tablets, link) {
		sweets_tablet_destroy(tablet);
	}
	struct sweets_tablet_pad *tablet_pad, *tablet_pad_tmp;
	wl_list_for_each_safe (
		tablet_pad, tablet_pad_tmp, &seat->tablet_pads, link) {
		sweets_tablet_pad_destroy(tablet_pad);
	}
	struct sweets_switch *input_switch, *switch_tmp;
	wl_list_for_each_safe (
		input_switch, switch_tmp, &seat->switches, link) {
		sweets_switch_destroy(input_switch);
	}

	wl_list_remove(&seat->new_input.link);
	wl_list_remove(&seat->request_set_cursor.link);
	wl_list_remove(&seat->request_set_shape.link);
	wl_list_remove(&seat->request_set_selection.link);
	wl_list_remove(&seat->request_set_primary_selection.link);

	sweets_drag_finish(seat);
	sweets_gestures_finish(seat);
	sweets_cursor_finish(seat);
	sweets_keybindings_finish(seat);
	wlr_seat_destroy(seat->wlr_seat);
	free(seat);
}
