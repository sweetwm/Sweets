#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_cursor_shape_v1.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "input/protocols/ime.h"
#include "input/seat/events.h"
#include "input/seat/gestures.h"
#include "session/lock.h"

// --- seat state ---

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

// --- lifecycle ---

#define SWEETS_SEAT_NAME "seat0"

struct seat_init_state {
	bool wlr_seat;
	bool keybindings;
	bool cursor;
	bool gestures;
	bool new_input;
	bool request_cursor;
	bool request_shape;
	bool request_selection;
	bool request_primary_selection;
	bool drag;
};

static void seat_release(
	struct sweets_seat *seat, const struct seat_init_state *state) {
	if (state->drag) {
		sweets_drag_finish(seat);
	}
	if (state->request_primary_selection) {
		wl_list_remove(&seat->request_set_primary_selection.link);
	}
	if (state->request_selection) {
		wl_list_remove(&seat->request_set_selection.link);
	}
	if (state->request_shape) {
		wl_list_remove(&seat->request_set_shape.link);
	}
	if (state->request_cursor) {
		wl_list_remove(&seat->request_set_cursor.link);
	}
	if (state->new_input) {
		wl_list_remove(&seat->new_input.link);
	}
	if (state->gestures) {
		sweets_gestures_finish(seat);
	}
	if (state->cursor) {
		sweets_cursor_finish(seat);
	}
	if (state->keybindings) {
		sweets_keybindings_finish(seat);
	}
	if (state->wlr_seat) {
		seat->wlr_seat->data = NULL;
		wlr_seat_destroy(seat->wlr_seat);
	}
	free(seat);
}

static void init_lists(struct sweets_seat *seat) {
	wl_list_init(&seat->keyboards);
	wl_list_init(&seat->pointers);
	wl_list_init(&seat->touches);
	wl_list_init(&seat->touch_points);
	wl_list_init(&seat->tablets);
	wl_list_init(&seat->tablet_pads);
	wl_list_init(&seat->switches);
	wl_list_init(&seat->shortcuts_inhibitors);
	wl_list_init(&seat->pointer_constraints);
}

struct sweets_seat *sweets_seat_create(struct sweets_compositor *compositor) {
	struct sweets_seat *seat = calloc(1, sizeof(*seat));
	if (seat == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate seat");
		return NULL;
	}
	seat->compositor = compositor;
	init_lists(seat);
	struct seat_init_state state = {0};

	seat->wlr_seat =
		wlr_seat_create(compositor->wl_display, SWEETS_SEAT_NAME);
	if (seat->wlr_seat == NULL) {
		wlr_log(WLR_ERROR, "failed to create wlr_seat");
		goto fail;
	}
	state.wlr_seat = true;
	seat->wlr_seat->data = seat;

	if (!sweets_keybindings_init(seat)) {
		goto fail;
	}
	state.keybindings = true;
	if (!sweets_cursor_init(seat)) {
		goto fail;
	}
	state.cursor = true;

	state.gestures = sweets_gestures_init(seat);
	if (!state.gestures) {
		wlr_log(WLR_ERROR, "pointer gestures disabled");
	}

	seat->new_input.notify = sweets_seat_handle_new_input;
	wl_signal_add(&compositor->backend->events.new_input, &seat->new_input);
	state.new_input = true;
	seat->request_set_cursor.notify = sweets_seat_handle_request_set_cursor;
	wl_signal_add(&seat->wlr_seat->events.request_set_cursor,
		&seat->request_set_cursor);
	state.request_cursor = true;

	struct wlr_cursor_shape_manager_v1 *cursor_shape =
		wlr_cursor_shape_manager_v1_create(compositor->wl_display, 1);
	if (cursor_shape == NULL) {
		wlr_log(WLR_ERROR, "failed to create cursor_shape manager");
		goto fail;
	}
	seat->request_set_shape.notify = sweets_seat_handle_request_set_shape;
	wl_signal_add(&cursor_shape->events.request_set_shape,
		&seat->request_set_shape);
	state.request_shape = true;

	seat->request_set_selection.notify =
		sweets_seat_handle_request_set_selection;
	wl_signal_add(&seat->wlr_seat->events.request_set_selection,
		&seat->request_set_selection);
	state.request_selection = true;
	seat->request_set_primary_selection.notify =
		sweets_seat_handle_request_set_primary_selection;
	wl_signal_add(&seat->wlr_seat->events.request_set_primary_selection,
		&seat->request_set_primary_selection);
	state.request_primary_selection = true;

	if (!sweets_drag_init(seat)) {
		goto fail;
	}
	state.drag = true;
	sweets_seat_update_capabilities(seat);
	return seat;

fail:
	seat_release(seat, &state);
	return NULL;
}

void sweets_seat_destroy(struct sweets_seat *seat) {
	if (seat == NULL) {
		return;
	}

	struct sweets_keyboard *keyboard, *keyboard_tmp;
	wl_list_for_each_safe (keyboard, keyboard_tmp, &seat->keyboards, link) {
		sweets_keyboard_destroy(keyboard);
	}
	struct sweets_pointer *pointer, *pointer_tmp;
	wl_list_for_each_safe (pointer, pointer_tmp, &seat->pointers, link) {
		sweets_pointer_destroy(pointer);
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

	const struct seat_init_state state = {
		.wlr_seat = true,
		.keybindings = true,
		.cursor = true,
		.gestures = seat->gestures != NULL,
		.new_input = true,
		.request_cursor = true,
		.request_shape = true,
		.request_selection = true,
		.request_primary_selection = true,
		.drag = true,
	};
	seat_release(seat, &state);
}
