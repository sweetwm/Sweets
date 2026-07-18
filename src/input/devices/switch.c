#include <stdlib.h>
#include <wlr/types/wlr_switch.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "process/spawn.h"

static bool switch_type_from_wlr(
	enum wlr_switch_type wlr_type, enum sweets_switch_type *type) {
	switch (wlr_type) {
	case WLR_SWITCH_TYPE_LID:
		*type = SWEETS_SWITCH_LID;
		return true;
	case WLR_SWITCH_TYPE_TABLET_MODE:
		*type = SWEETS_SWITCH_TABLET_MODE;
		return true;
	case WLR_SWITCH_TYPE_KEYPAD_SLIDE:
		*type = SWEETS_SWITCH_KEYPAD_SLIDE;
		return true;
	}
	return false;
}

static void handle_toggle(struct wl_listener *listener, void *data) {
	struct sweets_switch *input_switch =
		wl_container_of(listener, input_switch, toggle);
	struct wlr_switch_toggle_event *event = data;
	enum sweets_switch_type type;
	if (!switch_type_from_wlr(event->switch_type, &type)) {
		return;
	}
	bool enabled = event->switch_state == WLR_SWITCH_STATE_ON;
	struct sweets_config *config = input_switch->seat->compositor->config;
	for (size_t i = 0; i < config->switch_binding_count; i++) {
		struct sweets_switch_binding *binding =
			&config->switch_bindings[i];
		if (binding->type == type && binding->enabled == enabled) {
			sweets_spawn_detached(
				input_switch->seat->compositor->processes,
				binding->command);
		}
	}
}

void sweets_switch_destroy(struct sweets_switch *input_switch) {
	wl_list_remove(&input_switch->toggle.link);
	wl_list_remove(&input_switch->destroy.link);
	wl_list_remove(&input_switch->link);
	free(input_switch);
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_switch *input_switch =
		wl_container_of(listener, input_switch, destroy);
	sweets_switch_destroy(input_switch);
}

void sweets_switch_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct sweets_switch *input_switch = calloc(1, sizeof(*input_switch));
	if (input_switch == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate switch input");
		return;
	}
	input_switch->seat = seat;
	input_switch->device = device;
	struct wlr_switch *wlr_switch = wlr_switch_from_input_device(device);
	input_switch->toggle.notify = handle_toggle;
	wl_signal_add(&wlr_switch->events.toggle, &input_switch->toggle);
	input_switch->destroy.notify = handle_destroy;
	wl_signal_add(&device->events.destroy, &input_switch->destroy);
	wl_list_insert(&seat->switches, &input_switch->link);
	wlr_log(WLR_INFO, "new switch input %s", device->name);
}
