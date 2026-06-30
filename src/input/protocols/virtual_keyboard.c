#include "input/protocols/virtual_keyboard.h"

#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_virtual_keyboard_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

static void handle_new_virtual_keyboard(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, virtual_keyboard_new);
	struct wlr_virtual_keyboard_v1 *virtual_keyboard = data;
	if (compositor->seat == NULL) {
		return;
	}
	if (virtual_keyboard->seat != NULL &&
		virtual_keyboard->seat != compositor->seat->wlr_seat) {
		wlr_log(WLR_INFO,
			"ignoring virtual keyboard for unmanaged seat");
		return;
	}

	struct wlr_input_device *device = &virtual_keyboard->keyboard.base;
	sweets_keyboard_create(compositor->seat, device);
	sweets_seat_update_capabilities(compositor->seat);
}

static void handle_virtual_keyboard_manager_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, virtual_keyboard_destroy);
	wl_list_remove(&compositor->virtual_keyboard_new.link);
	wl_list_remove(&compositor->virtual_keyboard_destroy.link);
	compositor->virtual_keyboard_manager = NULL;
}

bool sweets_virtual_keyboard_init(struct sweets_compositor *compositor) {
	compositor->virtual_keyboard_manager =
		wlr_virtual_keyboard_manager_v1_create(compositor->wl_display);
	if (compositor->virtual_keyboard_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create virtual-keyboard manager");
		return false;
	}

	compositor->virtual_keyboard_new.notify = handle_new_virtual_keyboard;
	wl_signal_add(&compositor->virtual_keyboard_manager->events
			      .new_virtual_keyboard,
		&compositor->virtual_keyboard_new);
	compositor->virtual_keyboard_destroy.notify =
		handle_virtual_keyboard_manager_destroy;
	wl_signal_add(&compositor->virtual_keyboard_manager->events.destroy,
		&compositor->virtual_keyboard_destroy);
	return true;
}

void sweets_virtual_keyboard_finish(struct sweets_compositor *compositor) {
	if (compositor->virtual_keyboard_manager == NULL) {
		return;
	}
	wl_list_remove(&compositor->virtual_keyboard_new.link);
	wl_list_remove(&compositor->virtual_keyboard_destroy.link);
	compositor->virtual_keyboard_manager = NULL;
}
