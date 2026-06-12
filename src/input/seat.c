#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "sweets/input.h"
#include "sweets/server.h"

#define SWEETS_SEAT_NAME "seat0"

void sweets_seat_update_capabilities(struct sweets_seat *seat) {
	uint32_t caps = 0;
	if (!wl_list_empty(&seat->keyboards)) {
		caps |= WL_SEAT_CAPABILITY_KEYBOARD;
	}
	// The seat always has pointer capability, even if there are no pointers
	// attached
	caps |= WL_SEAT_CAPABILITY_POINTER;
	wlr_seat_set_capabilities(seat->wlr_seat, caps);
}

// A client requested to set the cursor image
static void seat_handle_request_set_cursor(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_cursor);
	struct wlr_seat_pointer_request_set_cursor_event *event = data;
	struct wlr_seat_client *focused =
		seat->wlr_seat->pointer_state.focused_client;
	if (focused == event->seat_client) {
		wlr_cursor_set_surface(seat->cursor, event->surface,
			event->hotspot_x, event->hotspot_y);
	}
}

static void seat_handle_request_set_selection(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, request_set_selection);
	struct wlr_seat_request_set_selection_event *event = data;
	wlr_seat_set_selection(seat->wlr_seat, event->source, event->serial);
}

static void seat_handle_new_input(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat = wl_container_of(listener, seat, new_input);
	struct wlr_input_device *device = data;

	switch (device->type) {
	case WLR_INPUT_DEVICE_KEYBOARD:
		sweets_keyboard_create(seat, device);
		break;
	case WLR_INPUT_DEVICE_POINTER:
		wlr_cursor_attach_input_device(seat->cursor, device);
		break;
	default:
		// Touch, tablet, and switch devices arrive in later (TODO)
		break;
	}

	sweets_seat_update_capabilities(seat);
}

struct sweets_seat *sweets_seat_create(struct sweets_server *server) {
	struct sweets_seat *seat = calloc(1, sizeof(*seat));
	if (seat == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate seat");
		return NULL;
	}
	seat->server = server;
	wl_list_init(&seat->keyboards);

	seat->wlr_seat = wlr_seat_create(server->wl_display, SWEETS_SEAT_NAME);
	if (seat->wlr_seat == NULL) {
		wlr_log(WLR_ERROR, "failed to create wlr_seat");
		free(seat);
		return NULL;
	}

	if (!sweets_cursor_init(seat)) {
		wlr_seat_destroy(seat->wlr_seat);
		free(seat);
		return NULL;
	}

	seat->new_input.notify = seat_handle_new_input;
	wl_signal_add(&server->backend->events.new_input, &seat->new_input);

	seat->request_set_cursor.notify = seat_handle_request_set_cursor;
	wl_signal_add(&seat->wlr_seat->events.request_set_cursor,
		&seat->request_set_cursor);
	seat->request_set_selection.notify = seat_handle_request_set_selection;
	wl_signal_add(&seat->wlr_seat->events.request_set_selection,
		&seat->request_set_selection);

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

	wl_list_remove(&seat->new_input.link);
	wl_list_remove(&seat->request_set_cursor.link);
	wl_list_remove(&seat->request_set_selection.link);

	sweets_cursor_finish(seat);
	// display global and is freed with the display
	wlr_seat_destroy(seat->wlr_seat);
	free(seat);
}
