#include <stdlib.h>
#include <wlr/types/wlr_seat.h>

#include "input/input.h"

static struct wlr_keyboard *fallback_keyboard(struct sweets_seat *seat) {
	if (wl_list_empty(&seat->keyboards)) {
		return NULL;
	}
	struct sweets_keyboard *fallback;
	fallback = wl_container_of(seat->keyboards.next, fallback, link);
	return fallback->wlr_keyboard;
}

void sweets_keyboard_destroy(struct sweets_keyboard *keyboard) {
	struct sweets_seat *seat = keyboard->seat;
	bool was_active =
		wlr_seat_get_keyboard(seat->wlr_seat) == keyboard->wlr_keyboard;

	wl_list_remove(&keyboard->modifiers.link);
	wl_list_remove(&keyboard->key.link);
	wl_list_remove(&keyboard->destroy.link);
	wl_list_remove(&keyboard->link);
	if (was_active) {
		// Detach wlroots before the device destroy continues
		wlr_seat_set_keyboard(seat->wlr_seat, fallback_keyboard(seat));
	}
	sweets_seat_update_capabilities(seat);
	free(keyboard);
}
