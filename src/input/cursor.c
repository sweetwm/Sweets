#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/util/log.h>

#include "sweets/input.h"
#include "sweets/server.h"

#define SWEETS_XCURSOR_SIZE 24

// Resolve what should happen at the cursor's current position
static void process_cursor_motion(struct sweets_seat *seat) {
	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, "default");
}

static void cursor_handle_motion(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_motion);
	struct wlr_pointer_motion_event *event = data;
	wlr_cursor_move(seat->cursor, &event->pointer->base, event->delta_x,
		event->delta_y);
	process_cursor_motion(seat);
}

static void cursor_handle_motion_absolute(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_motion_absolute);
	struct wlr_pointer_motion_absolute_event *event = data;
	wlr_cursor_warp_absolute(
		seat->cursor, &event->pointer->base, event->x, event->y);
	process_cursor_motion(seat);
}

static void cursor_handle_button(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_button);
	struct wlr_pointer_button_event *event = data;
	wlr_seat_pointer_notify_button(
		seat->wlr_seat, event->time_msec, event->button, event->state);
}

static void cursor_handle_axis(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat = wl_container_of(listener, seat, cursor_axis);
	struct wlr_pointer_axis_event *event = data;
	wlr_seat_pointer_notify_axis(seat->wlr_seat, event->time_msec,
		event->orientation, event->delta, event->delta_discrete,
		event->source, event->relative_direction);
}

static void cursor_handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_frame);
	wlr_seat_pointer_notify_frame(seat->wlr_seat);
}

bool sweets_cursor_init(struct sweets_seat *seat) {
	seat->cursor = wlr_cursor_create();
	if (seat->cursor == NULL) {
		wlr_log(WLR_ERROR, "failed to create cursor");
		return false;
	}
	wlr_cursor_attach_output_layout(
		seat->cursor, seat->server->output_layout);

	seat->xcursor_manager =
		wlr_xcursor_manager_create(NULL, SWEETS_XCURSOR_SIZE);
	if (seat->xcursor_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create xcursor manager");
		wlr_cursor_destroy(seat->cursor);
		seat->cursor = NULL;
		return false;
	}

	seat->cursor_motion.notify = cursor_handle_motion;
	wl_signal_add(&seat->cursor->events.motion, &seat->cursor_motion);
	seat->cursor_motion_absolute.notify = cursor_handle_motion_absolute;
	wl_signal_add(&seat->cursor->events.motion_absolute,
		&seat->cursor_motion_absolute);
	seat->cursor_button.notify = cursor_handle_button;
	wl_signal_add(&seat->cursor->events.button, &seat->cursor_button);
	seat->cursor_axis.notify = cursor_handle_axis;
	wl_signal_add(&seat->cursor->events.axis, &seat->cursor_axis);
	seat->cursor_frame.notify = cursor_handle_frame;
	wl_signal_add(&seat->cursor->events.frame, &seat->cursor_frame);

	return true;
}

void sweets_cursor_finish(struct sweets_seat *seat) {
	wl_list_remove(&seat->cursor_motion.link);
	wl_list_remove(&seat->cursor_motion_absolute.link);
	wl_list_remove(&seat->cursor_button.link);
	wl_list_remove(&seat->cursor_axis.link);
	wl_list_remove(&seat->cursor_frame.link);

	wlr_xcursor_manager_destroy(seat->xcursor_manager);
	wlr_cursor_destroy(seat->cursor);
}
