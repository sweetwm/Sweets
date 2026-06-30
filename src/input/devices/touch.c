#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_touch.h>
#include <wlr/util/log.h>

#include "input/input.h"
#include "session/idle.h"
#include "shell/view/view.h"

struct sweets_touch_point {
	struct wl_list link;
	struct sweets_touch *touch;
	int32_t id;
	double offset_x;
	double offset_y;
};

static struct sweets_touch_point *touch_point_find(
	struct sweets_touch *touch, int32_t id) {
	struct sweets_touch_point *point;
	wl_list_for_each (point, &touch->seat->touch_points, link) {
		if (point->touch == touch && point->id == id) {
			return point;
		}
	}
	return NULL;
}

static void touch_point_destroy(struct sweets_touch_point *point) {
	wl_list_remove(&point->link);
	free(point);
}

static void touch_coords(struct sweets_seat *seat, struct wlr_touch *touch,
	double x, double y, double *lx, double *ly) {
	wlr_cursor_absolute_to_layout_coords(
		seat->cursor, &touch->base, x, y, lx, ly);
}

static void handle_down(struct wl_listener *listener, void *data) {
	struct sweets_touch *touch = wl_container_of(listener, touch, down);
	struct wlr_touch_down_event *event = data;
	sweets_idle_notify_activity(touch->seat);
	double lx, ly, sx, sy;
	touch_coords(touch->seat, event->touch, event->x, event->y, &lx, &ly);
	struct wlr_surface *surface = NULL;
	struct sweets_view *view = sweets_view_at(
		touch->seat->compositor, lx, ly, &surface, &sx, &sy);
	if (surface == NULL ||
		!wlr_surface_accepts_touch(surface, touch->seat->wlr_seat)) {
		return;
	}

	struct sweets_touch_point *point = calloc(1, sizeof(*point));
	if (point == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate touch point");
		return;
	}
	point->touch = touch;
	point->id = event->touch_id;
	point->offset_x = lx - sx;
	point->offset_y = ly - sy;
	wl_list_insert(&touch->seat->touch_points, &point->link);
	wlr_seat_touch_notify_down(touch->seat->wlr_seat, surface,
		event->time_msec, event->touch_id, sx, sy);
	if (view != NULL) {
		sweets_view_focus(view);
	}
}

static void handle_motion(struct wl_listener *listener, void *data) {
	struct sweets_touch *touch = wl_container_of(listener, touch, motion);
	struct wlr_touch_motion_event *event = data;
	sweets_idle_notify_activity(touch->seat);
	struct sweets_touch_point *point =
		touch_point_find(touch, event->touch_id);
	if (point == NULL) {
		return;
	}

	double lx, ly;
	touch_coords(touch->seat, event->touch, event->x, event->y, &lx, &ly);
	sweets_drag_icons_move(touch->seat, lx, ly);
	wlr_seat_touch_notify_motion(touch->seat->wlr_seat, event->time_msec,
		event->touch_id, lx - point->offset_x, ly - point->offset_y);
}

static void handle_up(struct wl_listener *listener, void *data) {
	struct sweets_touch *touch = wl_container_of(listener, touch, up);
	struct wlr_touch_up_event *event = data;
	sweets_idle_notify_activity(touch->seat);
	struct sweets_touch_point *point =
		touch_point_find(touch, event->touch_id);
	if (point == NULL) {
		return;
	}
	wlr_seat_touch_notify_up(
		touch->seat->wlr_seat, event->time_msec, event->touch_id);
	touch_point_destroy(point);
}

static void cancel_touch_points(struct sweets_touch *touch, uint32_t time) {
	struct sweets_touch_point *point, *tmp;
	wl_list_for_each_safe (point, tmp, &touch->seat->touch_points, link) {
		if (point->touch != touch) {
			continue;
		}
		wlr_seat_touch_notify_up(
			touch->seat->wlr_seat, time, point->id);
		touch_point_destroy(point);
	}
}

static void handle_cancel(struct wl_listener *listener, void *data) {
	struct sweets_touch *touch = wl_container_of(listener, touch, cancel);
	struct wlr_touch_cancel_event *event = data;
	sweets_idle_notify_activity(touch->seat);
	cancel_touch_points(touch, event->time_msec);
}

static void handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_touch *touch = wl_container_of(listener, touch, frame);
	wlr_seat_touch_notify_frame(touch->seat->wlr_seat);
}

void sweets_touch_destroy(struct sweets_touch *touch) {
	cancel_touch_points(touch, 0);
	wlr_seat_touch_notify_frame(touch->seat->wlr_seat);
	wlr_cursor_detach_input_device(touch->seat->cursor, touch->device);
	wl_list_remove(&touch->down.link);
	wl_list_remove(&touch->up.link);
	wl_list_remove(&touch->motion.link);
	wl_list_remove(&touch->cancel.link);
	wl_list_remove(&touch->frame.link);
	wl_list_remove(&touch->destroy.link);
	wl_list_remove(&touch->link);
	sweets_seat_update_capabilities(touch->seat);
	free(touch);
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_touch *touch = wl_container_of(listener, touch, destroy);
	sweets_touch_destroy(touch);
}

void sweets_touch_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct sweets_touch *touch = calloc(1, sizeof(*touch));
	if (touch == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate touch input");
		return;
	}
	touch->seat = seat;
	touch->device = device;
	struct wlr_touch *wlr_touch = wlr_touch_from_input_device(device);
	wlr_cursor_attach_input_device(seat->cursor, device);
	touch->down.notify = handle_down;
	wl_signal_add(&wlr_touch->events.down, &touch->down);
	touch->up.notify = handle_up;
	wl_signal_add(&wlr_touch->events.up, &touch->up);
	touch->motion.notify = handle_motion;
	wl_signal_add(&wlr_touch->events.motion, &touch->motion);
	touch->cancel.notify = handle_cancel;
	wl_signal_add(&wlr_touch->events.cancel, &touch->cancel);
	touch->frame.notify = handle_frame;
	wl_signal_add(&wlr_touch->events.frame, &touch->frame);
	touch->destroy.notify = handle_destroy;
	wl_signal_add(&device->events.destroy, &touch->destroy);
	wl_list_insert(&seat->touches, &touch->link);
	wlr_log(WLR_INFO, "new touch input %s", device->name);
}
