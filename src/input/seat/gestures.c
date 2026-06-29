#include "input/seat/gestures.h"

#include <stdlib.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_pointer_gestures_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

struct sweets_gestures {
	struct sweets_seat *seat;
	struct wlr_pointer_gestures_v1 *manager;

	struct wl_listener swipe_begin;
	struct wl_listener swipe_update;
	struct wl_listener swipe_end;
	struct wl_listener pinch_begin;
	struct wl_listener pinch_update;
	struct wl_listener pinch_end;
	struct wl_listener hold_begin;
	struct wl_listener hold_end;
};

static void handle_swipe_begin(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, swipe_begin);
	struct wlr_pointer_swipe_begin_event *event = data;
	wlr_pointer_gestures_v1_send_swipe_begin(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->fingers);
}

static void handle_swipe_update(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, swipe_update);
	struct wlr_pointer_swipe_update_event *event = data;
	wlr_pointer_gestures_v1_send_swipe_update(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->dx,
		event->dy);
}

static void handle_swipe_end(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, swipe_end);
	struct wlr_pointer_swipe_end_event *event = data;
	wlr_pointer_gestures_v1_send_swipe_end(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->cancelled);
}

static void handle_pinch_begin(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, pinch_begin);
	struct wlr_pointer_pinch_begin_event *event = data;
	wlr_pointer_gestures_v1_send_pinch_begin(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->fingers);
}

static void handle_pinch_update(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, pinch_update);
	struct wlr_pointer_pinch_update_event *event = data;
	wlr_pointer_gestures_v1_send_pinch_update(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->dx,
		event->dy, event->scale, event->rotation);
}

static void handle_pinch_end(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, pinch_end);
	struct wlr_pointer_pinch_end_event *event = data;
	wlr_pointer_gestures_v1_send_pinch_end(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->cancelled);
}

static void handle_hold_begin(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, hold_begin);
	struct wlr_pointer_hold_begin_event *event = data;
	wlr_pointer_gestures_v1_send_hold_begin(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->fingers);
}

static void handle_hold_end(struct wl_listener *listener, void *data) {
	struct sweets_gestures *gestures =
		wl_container_of(listener, gestures, hold_end);
	struct wlr_pointer_hold_end_event *event = data;
	wlr_pointer_gestures_v1_send_hold_end(gestures->manager,
		gestures->seat->wlr_seat, event->time_msec, event->cancelled);
}

bool sweets_gestures_init(struct sweets_seat *seat) {
	struct sweets_gestures *gestures = calloc(1, sizeof(*gestures));
	if (gestures == NULL) {
		return false;
	}
	gestures->seat = seat;
	gestures->manager =
		wlr_pointer_gestures_v1_create(seat->compositor->wl_display);
	if (gestures->manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create pointer-gestures manager");
		free(gestures);
		return false;
	}

	struct wlr_cursor *cursor = seat->cursor;
	gestures->swipe_begin.notify = handle_swipe_begin;
	wl_signal_add(&cursor->events.swipe_begin, &gestures->swipe_begin);
	gestures->swipe_update.notify = handle_swipe_update;
	wl_signal_add(&cursor->events.swipe_update, &gestures->swipe_update);
	gestures->swipe_end.notify = handle_swipe_end;
	wl_signal_add(&cursor->events.swipe_end, &gestures->swipe_end);
	gestures->pinch_begin.notify = handle_pinch_begin;
	wl_signal_add(&cursor->events.pinch_begin, &gestures->pinch_begin);
	gestures->pinch_update.notify = handle_pinch_update;
	wl_signal_add(&cursor->events.pinch_update, &gestures->pinch_update);
	gestures->pinch_end.notify = handle_pinch_end;
	wl_signal_add(&cursor->events.pinch_end, &gestures->pinch_end);
	gestures->hold_begin.notify = handle_hold_begin;
	wl_signal_add(&cursor->events.hold_begin, &gestures->hold_begin);
	gestures->hold_end.notify = handle_hold_end;
	wl_signal_add(&cursor->events.hold_end, &gestures->hold_end);

	seat->gestures = gestures;
	return true;
}

void sweets_gestures_finish(struct sweets_seat *seat) {
	struct sweets_gestures *gestures = seat->gestures;
	if (gestures == NULL) {
		return;
	}
	wl_list_remove(&gestures->swipe_begin.link);
	wl_list_remove(&gestures->swipe_update.link);
	wl_list_remove(&gestures->swipe_end.link);
	wl_list_remove(&gestures->pinch_begin.link);
	wl_list_remove(&gestures->pinch_update.link);
	wl_list_remove(&gestures->pinch_end.link);
	wl_list_remove(&gestures->hold_begin.link);
	wl_list_remove(&gestures->hold_end.link);
	free(gestures);
	seat->gestures = NULL;
}
