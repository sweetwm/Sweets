#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/util/log.h>

#include "sweets/input.h"
#include "sweets/server.h"
#include "sweets/view.h"

#define SWEETS_XCURSOR_SIZE 24

// Hit-test the cursor position and send enter/motion events to the surface
// under it, or clear focus if there is no surface
static void process_cursor_motion(struct sweets_seat *seat, uint32_t time) {
	double sx, sy;
	struct wlr_surface *surface = NULL;
	sweets_view_at(seat->server, seat->cursor->x, seat->cursor->y, &surface,
		&sx, &sy);
	if (surface == NULL) {
		wlr_cursor_set_xcursor(
			seat->cursor, seat->xcursor_manager, "default");
		wlr_seat_pointer_clear_focus(seat->wlr_seat);
		return;
	}
	wlr_seat_pointer_notify_enter(seat->wlr_seat, surface, sx, sy);
	wlr_seat_pointer_notify_motion(seat->wlr_seat, time, sx, sy);
}

static void cursor_handle_motion(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_motion);
	struct wlr_pointer_motion_event *event = data;
	wlr_cursor_move(seat->cursor, &event->pointer->base, event->delta_x,
		event->delta_y);
	process_cursor_motion(seat, event->time_msec);
}

static void cursor_handle_motion_absolute(
	struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_motion_absolute);
	struct wlr_pointer_motion_absolute_event *event = data;
	wlr_cursor_warp_absolute(
		seat->cursor, &event->pointer->base, event->x, event->y);
	process_cursor_motion(seat, event->time_msec);
}

static void cursor_handle_button(struct wl_listener *listener, void *data) {
	struct sweets_seat *seat =
		wl_container_of(listener, seat, cursor_button);
	struct wlr_pointer_button_event *event = data;
	wlr_seat_pointer_notify_button(
		seat->wlr_seat, event->time_msec, event->button, event->state);

	// Click-to-focus: pressing on a view raises and focuses it
	if (event->state == WL_POINTER_BUTTON_STATE_PRESSED) {
		double sx, sy;
		struct wlr_surface *surface = NULL;
		struct sweets_view *view = sweets_view_at(seat->server,
			seat->cursor->x, seat->cursor->y, &surface, &sx, &sy);
		sweets_view_focus(view);
	}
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
