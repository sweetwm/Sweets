#include <assert.h>
#include <stdlib.h>

#include <wayland-server-protocol.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "input/input.h"

static struct wlr_keyboard *active_keyboard;
static struct wlr_keyboard *last_selected;
static uint32_t last_capabilities;
static size_t selection_updates;
static size_t capability_updates;

struct wlr_keyboard *sweets_test_get_keyboard(struct wlr_seat *seat) {
	return active_keyboard;
}

void sweets_test_set_keyboard(
	struct wlr_seat *seat, struct wlr_keyboard *keyboard) {
	active_keyboard = keyboard;
	last_selected = keyboard;
	selection_updates++;
}

void sweets_test_set_capabilities(
	struct wlr_seat *seat, uint32_t capabilities) {
	last_capabilities = capabilities;
	capability_updates++;
}

bool sweets_session_lock_active(struct sweets_compositor *compositor) {
	return false;
}

void sweets_ime_set_focus(
	struct sweets_seat *seat, struct wlr_surface *surface) {
}

static struct sweets_keyboard *add_keyboard(
	struct sweets_seat *seat, struct wlr_keyboard *wlr_keyboard) {
	struct sweets_keyboard *keyboard = calloc(1, sizeof(*keyboard));
	assert(keyboard != NULL);
	keyboard->seat = seat;
	keyboard->wlr_keyboard = wlr_keyboard;
	wl_list_init(&keyboard->modifiers.link);
	wl_list_init(&keyboard->key.link);
	wl_list_init(&keyboard->destroy.link);
	wl_list_insert(&seat->keyboards, &keyboard->link);
	return keyboard;
}

static size_t keyboard_count(struct sweets_seat *seat) {
	size_t count = 0;
	struct sweets_keyboard *keyboard;
	wl_list_for_each (keyboard, &seat->keyboards, link) {
		count++;
	}
	return count;
}

int main(void) {
	struct wlr_seat wlr_seat = {0};
	struct sweets_seat seat = {.wlr_seat = &wlr_seat};
	wl_list_init(&seat.keyboards);
	wl_list_init(&seat.touches);

	struct wlr_keyboard first_wlr = {0};
	struct wlr_keyboard active_wlr = {0};
	struct wlr_keyboard fallback_wlr = {0};
	struct sweets_keyboard *first = add_keyboard(&seat, &first_wlr);
	struct sweets_keyboard *active = add_keyboard(&seat, &active_wlr);
	struct sweets_keyboard *fallback = add_keyboard(&seat, &fallback_wlr);
	active_keyboard = &active_wlr;

	sweets_keyboard_destroy(first);
	assert(keyboard_count(&seat) == 2);
	assert(active_keyboard == &active_wlr);
	assert(selection_updates == 0);
	assert(capability_updates == 1);
	assert(last_capabilities ==
		(WL_SEAT_CAPABILITY_POINTER | WL_SEAT_CAPABILITY_KEYBOARD));

	sweets_keyboard_destroy(active);
	assert(keyboard_count(&seat) == 1);
	assert(active_keyboard == &fallback_wlr);
	assert(last_selected == &fallback_wlr);
	assert(selection_updates == 1);
	assert(capability_updates == 2);
	assert(last_capabilities ==
		(WL_SEAT_CAPABILITY_POINTER | WL_SEAT_CAPABILITY_KEYBOARD));

	sweets_keyboard_destroy(fallback);
	assert(wl_list_empty(&seat.keyboards));
	assert(active_keyboard == NULL);
	assert(last_selected == NULL);
	assert(selection_updates == 2);
	assert(capability_updates == 3);
	assert(last_capabilities == WL_SEAT_CAPABILITY_POINTER);
	return 0;
}
