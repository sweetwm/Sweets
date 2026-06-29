#include "input/protocols/shortcuts_inhibit.h"

#include <stdlib.h>
#include <wlr/types/wlr_keyboard_shortcuts_inhibit_v1.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

struct sweets_shortcuts_inhibitor {
	struct wl_list link; // sweets_seat.shortcuts_inhibitors
	struct wlr_keyboard_shortcuts_inhibitor_v1 *inhibitor;

	struct wl_listener destroy;
};

static void inhibitor_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_shortcuts_inhibitor *inhibitor =
		wl_container_of(listener, inhibitor, destroy);

	wl_list_remove(&inhibitor->destroy.link);
	wl_list_remove(&inhibitor->link);
	free(inhibitor);
}

static void manager_handle_new_inhibitor(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor = wl_container_of(
		listener, compositor, shortcuts_inhibit_new_inhibitor);
	struct wlr_keyboard_shortcuts_inhibitor_v1 *wlr_inhibitor = data;
	struct sweets_seat *seat = compositor->seat;

	if (seat == NULL || wlr_inhibitor->seat != seat->wlr_seat) {
		return;
	}

	struct sweets_shortcuts_inhibitor *inhibitor =
		calloc(1, sizeof(*inhibitor));
	if (inhibitor == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate shortcuts inhibitor");
		return;
	}

	inhibitor->inhibitor = wlr_inhibitor;
	inhibitor->destroy.notify = inhibitor_handle_destroy;
	wl_signal_add(&wlr_inhibitor->events.destroy, &inhibitor->destroy);
	wl_list_insert(&seat->shortcuts_inhibitors, &inhibitor->link);

	wlr_keyboard_shortcuts_inhibitor_v1_activate(wlr_inhibitor);
}

static void manager_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor = wl_container_of(
		listener, compositor, shortcuts_inhibit_destroy);

	wl_list_remove(&compositor->shortcuts_inhibit_new_inhibitor.link);
	wl_list_remove(&compositor->shortcuts_inhibit_destroy.link);
	compositor->shortcuts_inhibit_manager = NULL;
}

bool sweets_shortcuts_inhibit_init(struct sweets_compositor *compositor) {
	compositor->shortcuts_inhibit_manager =
		wlr_keyboard_shortcuts_inhibit_v1_create(
			compositor->wl_display);
	if (compositor->shortcuts_inhibit_manager == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create keyboard shortcuts inhibitor");
		return false;
	}

	compositor->shortcuts_inhibit_new_inhibitor.notify =
		manager_handle_new_inhibitor;
	wl_signal_add(
		&compositor->shortcuts_inhibit_manager->events.new_inhibitor,
		&compositor->shortcuts_inhibit_new_inhibitor);
	compositor->shortcuts_inhibit_destroy.notify = manager_handle_destroy;
	wl_signal_add(&compositor->shortcuts_inhibit_manager->events.destroy,
		&compositor->shortcuts_inhibit_destroy);
	return true;
}

void sweets_shortcuts_inhibit_finish(struct sweets_compositor *compositor) {
	if (compositor->shortcuts_inhibit_manager != NULL) {
		wl_list_remove(
			&compositor->shortcuts_inhibit_new_inhibitor.link);
		wl_list_remove(&compositor->shortcuts_inhibit_destroy.link);
		compositor->shortcuts_inhibit_manager = NULL;
	}
	if (compositor->seat == NULL) {
		return;
	}

	struct sweets_shortcuts_inhibitor *inhibitor, *tmp;
	wl_list_for_each_safe (
		inhibitor, tmp, &compositor->seat->shortcuts_inhibitors, link) {
		if (inhibitor->inhibitor->active) {
			wlr_keyboard_shortcuts_inhibitor_v1_deactivate(
				inhibitor->inhibitor);
		}
		wl_list_remove(&inhibitor->destroy.link);
		wl_list_remove(&inhibitor->link);
		free(inhibitor);
	}
}

bool sweets_shortcuts_inhibited(struct sweets_seat *seat) {
	if (seat == NULL || seat->wlr_seat == NULL) {
		return false;
	}
	struct wlr_surface *focused =
		seat->wlr_seat->keyboard_state.focused_surface;
	if (focused == NULL) {
		return false;
	}

	struct sweets_shortcuts_inhibitor *inhibitor;
	wl_list_for_each (inhibitor, &seat->shortcuts_inhibitors, link) {
		if (inhibitor->inhibitor->active &&
			inhibitor->inhibitor->surface == focused) {
			return true;
		}
	}
	return false;
}
