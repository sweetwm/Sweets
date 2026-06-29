#include <libinput.h>
#include <stdlib.h>
#include <wlr/backend/libinput.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_tablet_pad.h>
#include <wlr/types/wlr_tablet_tool.h>
#include <wlr/types/wlr_tablet_v2.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

static void handle_surface_destroy(struct wl_listener *listener, void *data);

static void pad_set_surface(
	struct sweets_tablet_pad *pad, struct wlr_surface *surface) {
	if (pad->surface == surface) {
		return;
	}
	if (pad->surface != NULL) {
		wlr_tablet_v2_tablet_pad_notify_leave(
			pad->pad_v2, pad->surface);
		wl_list_remove(&pad->surface_destroy.link);
		wl_list_init(&pad->surface_destroy.link);
		pad->surface = NULL;
	}
	if (surface == NULL || pad->tablet == NULL ||
		!wlr_surface_accepts_tablet_v2(
			surface, pad->tablet->tablet_v2)) {
		return;
	}
	wlr_tablet_v2_tablet_pad_notify_enter(
		pad->pad_v2, pad->tablet->tablet_v2, surface);
	pad->surface = surface;
	pad->surface_destroy.notify = handle_surface_destroy;
	wl_signal_add(&surface->events.destroy, &pad->surface_destroy);
}

static void handle_surface_destroy(struct wl_listener *listener, void *data) {
	struct sweets_tablet_pad *pad =
		wl_container_of(listener, pad, surface_destroy);
	pad_set_surface(pad, NULL);
}

static void pad_attach_tablet(
	struct sweets_tablet_pad *pad, struct sweets_tablet *tablet) {
	if (pad->tablet == tablet) {
		return;
	}
	pad_set_surface(pad, NULL);
	pad->tablet = tablet;
}

static bool same_libinput_group(
	struct wlr_input_device *first, struct wlr_input_device *second) {
	if (!wlr_input_device_is_libinput(first) ||
		!wlr_input_device_is_libinput(second)) {
		return false;
	}
	struct libinput_device *first_device =
		wlr_libinput_get_device_handle(first);
	struct libinput_device *second_device =
		wlr_libinput_get_device_handle(second);
	if (first_device == NULL || second_device == NULL) {
		return false;
	}
	struct libinput_device_group *first_group =
		libinput_device_get_device_group(first_device);
	struct libinput_device_group *second_group =
		libinput_device_get_device_group(second_device);
	return first_group != NULL && first_group == second_group;
}

void sweets_tablet_pads_attach_tablet(struct sweets_tablet *tablet) {
	struct sweets_tablet_pad *pad;
	wl_list_for_each (pad, &tablet->seat->tablet_pads, link) {
		if (pad->tablet == NULL &&
			same_libinput_group(pad->device, tablet->device)) {
			pad_attach_tablet(pad, tablet);
		}
	}
}

void sweets_tablet_pads_detach_tablet(struct sweets_tablet *tablet) {
	struct sweets_tablet_pad *pad;
	wl_list_for_each (pad, &tablet->seat->tablet_pads, link) {
		if (pad->tablet == tablet) {
			pad_set_surface(pad, NULL);
			pad->tablet = NULL;
		}
	}
}

void sweets_tablet_pads_set_surface(
	struct sweets_tablet *tablet, struct wlr_surface *surface) {
	struct sweets_tablet_pad *pad;
	wl_list_for_each (pad, &tablet->seat->tablet_pads, link) {
		if (pad->tablet == tablet) {
			pad_set_surface(pad, surface);
		}
	}
}

static void handle_attach(struct wl_listener *listener, void *data) {
	struct sweets_tablet_pad *pad = wl_container_of(listener, pad, attach);
	struct wlr_tablet_tool *tool = data;
	struct sweets_tablet_tool *tablet_tool =
		tool != NULL ? tool->data : NULL;
	if (tablet_tool != NULL) {
		pad_attach_tablet(pad, tablet_tool->tablet);
	}
}

static void handle_button(struct wl_listener *listener, void *data) {
	struct sweets_tablet_pad *pad = wl_container_of(listener, pad, button);
	struct wlr_tablet_pad_button_event *event = data;
	if (pad->surface == NULL) {
		return;
	}
	wlr_tablet_v2_tablet_pad_notify_mode(
		pad->pad_v2, event->group, event->mode, event->time_msec);
	wlr_tablet_v2_tablet_pad_notify_button(pad->pad_v2, event->button,
		event->time_msec,
		event->state == WLR_BUTTON_PRESSED
			? ZWP_TABLET_PAD_V2_BUTTON_STATE_PRESSED
			: ZWP_TABLET_PAD_V2_BUTTON_STATE_RELEASED);
}

static void handle_ring(struct wl_listener *listener, void *data) {
	struct sweets_tablet_pad *pad = wl_container_of(listener, pad, ring);
	struct wlr_tablet_pad_ring_event *event = data;
	if (pad->surface != NULL) {
		wlr_tablet_v2_tablet_pad_notify_ring(pad->pad_v2, event->ring,
			event->position,
			event->source == WLR_TABLET_PAD_RING_SOURCE_FINGER,
			event->time_msec);
	}
}

static void handle_strip(struct wl_listener *listener, void *data) {
	struct sweets_tablet_pad *pad = wl_container_of(listener, pad, strip);
	struct wlr_tablet_pad_strip_event *event = data;
	if (pad->surface != NULL) {
		wlr_tablet_v2_tablet_pad_notify_strip(pad->pad_v2, event->strip,
			event->position,
			event->source == WLR_TABLET_PAD_STRIP_SOURCE_FINGER,
			event->time_msec);
	}
}

void sweets_tablet_pad_destroy(struct sweets_tablet_pad *pad) {
	pad_set_surface(pad, NULL);
	wl_list_remove(&pad->attach.link);
	wl_list_remove(&pad->button.link);
	wl_list_remove(&pad->ring.link);
	wl_list_remove(&pad->strip.link);
	wl_list_remove(&pad->destroy.link);
	wl_list_remove(&pad->link);
	free(pad);
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_tablet_pad *pad = wl_container_of(listener, pad, destroy);
	sweets_tablet_pad_destroy(pad);
}

void sweets_tablet_pad_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct sweets_tablet_pad *pad = calloc(1, sizeof(*pad));
	if (pad == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate tablet pad");
		return;
	}
	pad->seat = seat;
	pad->device = device;
	pad->pad = wlr_tablet_pad_from_input_device(device);
	pad->pad_v2 = wlr_tablet_pad_create(
		seat->compositor->tablet_manager, seat->wlr_seat, device);
	if (pad->pad_v2 == NULL) {
		wlr_log(WLR_ERROR, "failed to create tablet-v2 pad");
		free(pad);
		return;
	}
	wl_list_init(&pad->surface_destroy.link);
	pad->attach.notify = handle_attach;
	wl_signal_add(&pad->pad->events.attach_tablet, &pad->attach);
	pad->button.notify = handle_button;
	wl_signal_add(&pad->pad->events.button, &pad->button);
	pad->ring.notify = handle_ring;
	wl_signal_add(&pad->pad->events.ring, &pad->ring);
	pad->strip.notify = handle_strip;
	wl_signal_add(&pad->pad->events.strip, &pad->strip);
	pad->destroy.notify = handle_destroy;
	wl_signal_add(&device->events.destroy, &pad->destroy);
	wl_list_insert(&seat->tablet_pads, &pad->link);
	struct sweets_tablet *tablet;
	wl_list_for_each (tablet, &seat->tablets, link) {
		if (same_libinput_group(device, tablet->device)) {
			pad_attach_tablet(pad, tablet);
			break;
		}
	}
	wlr_log(WLR_INFO, "new tablet pad %s", device->name);
}
