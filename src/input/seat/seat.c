#include <wayland-server-protocol.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "session/lock.h"

void sweets_seat_update_capabilities(struct sweets_seat *seat) {
	uint32_t caps = WL_SEAT_CAPABILITY_POINTER;
	if (!wl_list_empty(&seat->keyboards)) {
		caps |= WL_SEAT_CAPABILITY_KEYBOARD;
	}
	if (!wl_list_empty(&seat->touches)) {
		caps |= WL_SEAT_CAPABILITY_TOUCH;
	}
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
