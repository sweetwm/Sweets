#include "input/protocols/virtual_pointer.h"

#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_virtual_pointer_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

static void handle_new_virtual_pointer(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, virtual_pointer_new);
	struct wlr_virtual_pointer_v1_new_pointer_event *event = data;
	if (compositor->seat == NULL || compositor->seat->cursor == NULL) {
		return;
	}
	if (event->suggested_seat != NULL &&
		event->suggested_seat != compositor->seat->wlr_seat) {
		wlr_log(WLR_INFO,
			"ignoring virtual pointer for unmanaged seat");
		return;
	}

	struct wlr_input_device *device = &event->new_pointer->pointer.base;
	wlr_cursor_attach_input_device(compositor->seat->cursor, device);
	if (event->suggested_output != NULL) {
		wlr_cursor_map_input_to_output(compositor->seat->cursor, device,
			event->suggested_output);
	}
	sweets_seat_update_capabilities(compositor->seat);
}

static void handle_virtual_pointer_manager_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, virtual_pointer_destroy);
	wl_list_remove(&compositor->virtual_pointer_new.link);
	wl_list_remove(&compositor->virtual_pointer_destroy.link);
	compositor->virtual_pointer_manager = NULL;
}

bool sweets_virtual_pointer_init(struct sweets_compositor *compositor) {
	compositor->virtual_pointer_manager =
		wlr_virtual_pointer_manager_v1_create(compositor->wl_display);
	if (compositor->virtual_pointer_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create virtual-pointer manager");
		return false;
	}

	compositor->virtual_pointer_new.notify = handle_new_virtual_pointer;
	wl_signal_add(&compositor->virtual_pointer_manager->events
			      .new_virtual_pointer,
		&compositor->virtual_pointer_new);
	compositor->virtual_pointer_destroy.notify =
		handle_virtual_pointer_manager_destroy;
	wl_signal_add(&compositor->virtual_pointer_manager->events.destroy,
		&compositor->virtual_pointer_destroy);
	return true;
}

void sweets_virtual_pointer_finish(struct sweets_compositor *compositor) {
	if (compositor->virtual_pointer_manager == NULL) {
		return;
	}
	wl_list_remove(&compositor->virtual_pointer_new.link);
	wl_list_remove(&compositor->virtual_pointer_destroy.link);
	compositor->virtual_pointer_manager = NULL;
}
