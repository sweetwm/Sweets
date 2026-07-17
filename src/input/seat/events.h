#ifndef SWEETS_INPUT_SEAT_EVENTS_H
#define SWEETS_INPUT_SEAT_EVENTS_H

#include <wayland-server-core.h>

struct sweets_pointer;

void sweets_seat_handle_new_input(struct wl_listener *listener, void *data);
void sweets_seat_handle_request_set_cursor(
	struct wl_listener *listener, void *data);
void sweets_seat_handle_request_set_shape(
	struct wl_listener *listener, void *data);
void sweets_seat_handle_request_set_selection(
	struct wl_listener *listener, void *data);
void sweets_seat_handle_request_set_primary_selection(
	struct wl_listener *listener, void *data);

void sweets_pointer_destroy(struct sweets_pointer *pointer);

#endif
