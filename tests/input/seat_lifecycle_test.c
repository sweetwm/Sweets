#include <assert.h>
#include <stdbool.h>
#include <stddef.h>

#include <wlr/backend.h>
#include <wlr/types/wlr_cursor_shape_v1.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "input/input.h"

enum failure_stage {
	FAIL_WLR_SEAT,
	FAIL_KEYBINDINGS,
	FAIL_CURSOR,
	FAIL_CURSOR_SHAPE,
	FAIL_DRAG,
	FAIL_NONE,
};

enum cleanup_step {
	CLEAN_DRAG,
	CLEAN_GESTURES,
	CLEAN_CURSOR,
	CLEAN_KEYBINDINGS,
	CLEAN_WLR_SEAT,
};

static enum failure_stage failure;
static bool gestures_available;
static struct wlr_seat wlr_seat;
static struct wlr_cursor_shape_manager_v1 cursor_shape;
static enum cleanup_step cleanup[5];
static size_t cleanup_count;
static size_t capability_updates;

static void record_cleanup(enum cleanup_step step) {
	assert(cleanup_count < sizeof(cleanup) / sizeof(cleanup[0]));
	cleanup[cleanup_count++] = step;
}

struct wlr_seat *sweets_test_wlr_seat_create(
	struct wl_display *display, const char *name) {
	return failure == FAIL_WLR_SEAT ? NULL : &wlr_seat;
}

void sweets_test_wlr_seat_destroy(struct wlr_seat *seat) {
	assert(seat == &wlr_seat);
	assert(seat->data == NULL);
	record_cleanup(CLEAN_WLR_SEAT);
}

struct wlr_cursor_shape_manager_v1 *sweets_test_cursor_shape_create(
	struct wl_display *display, uint32_t version) {
	return failure == FAIL_CURSOR_SHAPE ? NULL : &cursor_shape;
}

bool sweets_keybindings_init(struct sweets_seat *seat) {
	return failure != FAIL_KEYBINDINGS;
}

void sweets_keybindings_finish(struct sweets_seat *seat) {
	record_cleanup(CLEAN_KEYBINDINGS);
}

bool sweets_cursor_init(struct sweets_seat *seat) {
	return failure != FAIL_CURSOR;
}

void sweets_cursor_finish(struct sweets_seat *seat) {
	record_cleanup(CLEAN_CURSOR);
}

bool sweets_gestures_init(struct sweets_seat *seat) {
	if (gestures_available) {
		seat->gestures = (struct sweets_gestures *)seat;
	}
	return gestures_available;
}

void sweets_gestures_finish(struct sweets_seat *seat) {
	assert(seat->gestures != NULL);
	seat->gestures = NULL;
	record_cleanup(CLEAN_GESTURES);
}

bool sweets_drag_init(struct sweets_seat *seat) {
	return failure != FAIL_DRAG;
}

void sweets_drag_finish(struct sweets_seat *seat) {
	record_cleanup(CLEAN_DRAG);
}

void sweets_seat_update_capabilities(struct sweets_seat *seat) {
	capability_updates++;
}

void sweets_seat_handle_new_input(struct wl_listener *listener, void *data) {
}

void sweets_seat_handle_request_set_cursor(
	struct wl_listener *listener, void *data) {
}

void sweets_seat_handle_request_set_shape(
	struct wl_listener *listener, void *data) {
}

void sweets_seat_handle_request_set_selection(
	struct wl_listener *listener, void *data) {
}

void sweets_seat_handle_request_set_primary_selection(
	struct wl_listener *listener, void *data) {
}

void sweets_keyboard_destroy(struct sweets_keyboard *keyboard) {
	assert(false);
}

void sweets_pointer_destroy(struct sweets_pointer *pointer) {
	assert(false);
}

void sweets_touch_destroy(struct sweets_touch *touch) {
	assert(false);
}

void sweets_tablet_destroy(struct sweets_tablet *tablet) {
	assert(false);
}

void sweets_tablet_pad_destroy(struct sweets_tablet_pad *pad) {
	assert(false);
}

void sweets_switch_destroy(struct sweets_switch *input_switch) {
	assert(false);
}

static void reset(
	struct sweets_compositor *compositor, struct wlr_backend *backend) {
	*compositor = (struct sweets_compositor){.backend = backend};
	*backend = (struct wlr_backend){0};
	wlr_seat = (struct wlr_seat){0};
	cursor_shape = (struct wlr_cursor_shape_manager_v1){0};
	wl_signal_init(&backend->events.new_input);
	wl_signal_init(&wlr_seat.events.request_set_cursor);
	wl_signal_init(&wlr_seat.events.request_set_selection);
	wl_signal_init(&wlr_seat.events.request_set_primary_selection);
	wl_signal_init(&cursor_shape.events.request_set_shape);
	cleanup_count = 0;
	capability_updates = 0;
	gestures_available = true;
}

static void assert_listeners_empty(struct wlr_backend *backend) {
	assert(wl_list_empty(&backend->events.new_input.listener_list));
	assert(wl_list_empty(
		&wlr_seat.events.request_set_cursor.listener_list));
	assert(wl_list_empty(
		&wlr_seat.events.request_set_selection.listener_list));
	assert(wl_list_empty(
		&wlr_seat.events.request_set_primary_selection.listener_list));
	assert(wl_list_empty(
		&cursor_shape.events.request_set_shape.listener_list));
}

static void assert_cleanup(
	const enum cleanup_step *expected, size_t expected_count) {
	assert(cleanup_count == expected_count);
	for (size_t i = 0; i < expected_count; i++) {
		assert(cleanup[i] == expected[i]);
	}
}

int main(void) {
	struct sweets_compositor compositor;
	struct wlr_backend backend;

	for (failure = FAIL_WLR_SEAT; failure <= FAIL_DRAG; failure++) {
		reset(&compositor, &backend);
		assert(sweets_seat_create(&compositor) == NULL);
		assert(capability_updates == 0);
		assert_listeners_empty(&backend);

		if (failure == FAIL_WLR_SEAT) {
			assert(cleanup_count == 0);
		} else if (failure == FAIL_KEYBINDINGS) {
			const enum cleanup_step expected[] = {CLEAN_WLR_SEAT};
			assert_cleanup(expected, 1);
		} else if (failure == FAIL_CURSOR) {
			const enum cleanup_step expected[] = {
				CLEAN_KEYBINDINGS, CLEAN_WLR_SEAT};
			assert_cleanup(expected, 2);
		} else {
			const enum cleanup_step expected[] = {CLEAN_GESTURES,
				CLEAN_CURSOR, CLEAN_KEYBINDINGS,
				CLEAN_WLR_SEAT};
			assert_cleanup(expected, 4);
		}
	}

	reset(&compositor, &backend);
	failure = FAIL_CURSOR_SHAPE;
	gestures_available = false;
	assert(sweets_seat_create(&compositor) == NULL);
	const enum cleanup_step no_gestures[] = {
		CLEAN_CURSOR, CLEAN_KEYBINDINGS, CLEAN_WLR_SEAT};
	assert_cleanup(no_gestures, 3);
	assert_listeners_empty(&backend);

	reset(&compositor, &backend);
	failure = FAIL_NONE;
	struct sweets_seat *seat = sweets_seat_create(&compositor);
	assert(seat != NULL);
	assert(capability_updates == 1);
	assert(!wl_list_empty(&backend.events.new_input.listener_list));
	assert(!wl_list_empty(
		&wlr_seat.events.request_set_cursor.listener_list));
	assert(!wl_list_empty(
		&cursor_shape.events.request_set_shape.listener_list));
	sweets_seat_destroy(seat);
	const enum cleanup_step complete[] = {CLEAN_DRAG, CLEAN_GESTURES,
		CLEAN_CURSOR, CLEAN_KEYBINDINGS, CLEAN_WLR_SEAT};
	assert_cleanup(complete, 5);
	assert_listeners_empty(&backend);
	return 0;
}
