#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon.h>

#include "sweets/input.h"
#include "sweets/keybindings.h"
#include "sweets/log.h"
#include "sweets/server.h"

#define SWEETS_KEY_REPEAT_RATE 25
#define SWEETS_KEY_REPEAT_DELAY 600

static void keyboard_handle_modifiers(
	struct wl_listener *listener, void *data) {
	struct sweets_keyboard *keyboard =
		wl_container_of(listener, keyboard, modifiers);
	struct wlr_seat *seat = keyboard->seat->wlr_seat;
	// Route modifier state through this keyboard's slot on the seat
	wlr_seat_set_keyboard(seat, keyboard->wlr_keyboard);
	wlr_seat_keyboard_notify_modifiers(
		seat, &keyboard->wlr_keyboard->modifiers);
}

static void keyboard_handle_key(struct wl_listener *listener, void *data) {
	struct sweets_keyboard *keyboard =
		wl_container_of(listener, keyboard, key);
	struct wlr_keyboard_key_event *event = data;
	struct wlr_keyboard *wlr_keyboard = keyboard->wlr_keyboard;
	struct wlr_seat *seat = keyboard->seat->wlr_seat;

	bool handled = false;
	if (event->state == WL_KEYBOARD_KEY_STATE_PRESSED) {
		uint32_t modifiers = wlr_keyboard_get_modifiers(wlr_keyboard);
		// libinput keycodes are offset by 8 from xkb keycodes. Match
		// against the unshifted (level 0) keysyms so bindings are
		// layout stable and Shift is read from the modifier mask
		// instead
		uint32_t keycode = event->keycode + 8;
		xkb_layout_index_t layout = xkb_state_key_get_layout(
			wlr_keyboard->xkb_state, keycode);
		const xkb_keysym_t *syms;
		int nsyms = xkb_keymap_key_get_syms_by_level(
			wlr_keyboard->keymap, keycode, layout, 0, &syms);
		for (int i = 0; i < nsyms && !handled; i++) {
			handled = sweets_keybinding_dispatch(
				keyboard->seat->server, syms[i], modifiers);
		}
	}

	if (!handled) {
		wlr_seat_set_keyboard(seat, wlr_keyboard);
		wlr_seat_keyboard_notify_key(
			seat, event->time_msec, event->keycode, event->state);
	}
}

static void keyboard_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_keyboard *keyboard =
		wl_container_of(listener, keyboard, destroy);
	sweets_keyboard_destroy(keyboard);
}

void sweets_keyboard_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct wlr_keyboard *wlr_keyboard =
		wlr_keyboard_from_input_device(device);

	struct sweets_keyboard *keyboard = calloc(1, sizeof(*keyboard));
	if (keyboard == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate keyboard");
		return;
	}
	keyboard->seat = seat;
	keyboard->wlr_keyboard = wlr_keyboard;

	// Compile the default xkb keymap from environment variables
	struct xkb_context *context = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
	struct xkb_keymap *keymap = NULL;
	if (context != NULL) {
		keymap = xkb_keymap_new_from_names(
			context, NULL, XKB_KEYMAP_COMPILE_NO_FLAGS);
	}
	if (keymap != NULL) {
		wlr_keyboard_set_keymap(wlr_keyboard, keymap);
		xkb_keymap_unref(keymap);
	} else {
		// Recoverable: the keyboard keeps the backend's default keymap
		sweets_log_warn("failed to compile xkb keymap; "
				"keeping backend default");
	}
	if (context != NULL) {
		xkb_context_unref(context);
	}
	wlr_keyboard_set_repeat_info(
		wlr_keyboard, SWEETS_KEY_REPEAT_RATE, SWEETS_KEY_REPEAT_DELAY);

	keyboard->modifiers.notify = keyboard_handle_modifiers;
	wl_signal_add(&wlr_keyboard->events.modifiers, &keyboard->modifiers);
	keyboard->key.notify = keyboard_handle_key;
	wl_signal_add(&wlr_keyboard->events.key, &keyboard->key);
	keyboard->destroy.notify = keyboard_handle_destroy;
	wl_signal_add(&device->events.destroy, &keyboard->destroy);

	wlr_seat_set_keyboard(seat->wlr_seat, wlr_keyboard);
	wl_list_insert(&seat->keyboards, &keyboard->link);

	wlr_log(WLR_INFO, "new keyboard %s", device->name);
}

void sweets_keyboard_destroy(struct sweets_keyboard *keyboard) {
	wl_list_remove(&keyboard->modifiers.link);
	wl_list_remove(&keyboard->key.link);
	wl_list_remove(&keyboard->destroy.link);
	wl_list_remove(&keyboard->link);
	free(keyboard);
}
