#include "ipc/input/match.h"

#include <libinput.h>
#include <wlr/backend/libinput.h>

#include <stdbool.h>
#include <stddef.h>
#include <string.h>
#include <strings.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>

#include "compositor/compositor.h"
#include "input/input.h"

static bool contains_casefold(const char *haystack, const char *needle) {
	if (haystack == NULL || needle == NULL || needle[0] == '\0') {
		return false;
	}
	size_t needle_len = strlen(needle);
	for (const char *scan = haystack; *scan != '\0'; scan++) {
		if (strncasecmp(scan, needle, needle_len) == 0) {
			return true;
		}
	}
	return false;
}

const char *sweets_ipc_input_kind_name(enum sweets_ipc_input_kind kind) {
	switch (kind) {
	case SWEETS_IPC_INPUT_KEYBOARD:
		return "keyboard";
	case SWEETS_IPC_INPUT_POINTER:
		return "pointer";
	case SWEETS_IPC_INPUT_TOUCH:
		return "touch";
	case SWEETS_IPC_INPUT_TABLET:
		return "tablet";
	case SWEETS_IPC_INPUT_TABLET_PAD:
		return "tablet_pad";
	case SWEETS_IPC_INPUT_SWITCH:
		return "switch";
	}
	return "unknown";
}

enum sweets_ipc_input_match_status sweets_ipc_find_input(
	struct sweets_compositor *compositor, const char *substring,
	struct sweets_ipc_input_match *match) {
	if (compositor == NULL || compositor->seat == NULL ||
		substring == NULL || match == NULL || substring[0] == '\0') {
		return SWEETS_IPC_INPUT_MATCH_NONE;
	}

	unsigned int matches = 0;
	struct sweets_keyboard *keyboard;
	wl_list_for_each (keyboard, &compositor->seat->keyboards, link) {
		struct wlr_input_device *device = &keyboard->wlr_keyboard->base;
		if (contains_casefold(device->name, substring)) {
			match->kind = SWEETS_IPC_INPUT_KEYBOARD;
			match->device = device;
			matches++;
		}
	}

	struct sweets_pointer *pointer;
	wl_list_for_each (pointer, &compositor->seat->pointers, link) {
		if (contains_casefold(pointer->device->name, substring)) {
			match->kind = SWEETS_IPC_INPUT_POINTER;
			match->device = pointer->device;
			matches++;
		}
	}

	struct sweets_touch *touch;
	wl_list_for_each (touch, &compositor->seat->touches, link) {
		if (contains_casefold(touch->device->name, substring)) {
			match->kind = SWEETS_IPC_INPUT_TOUCH;
			match->device = touch->device;
			matches++;
		}
	}

	struct sweets_tablet *tablet;
	wl_list_for_each (tablet, &compositor->seat->tablets, link) {
		if (contains_casefold(tablet->device->name, substring)) {
			match->kind = SWEETS_IPC_INPUT_TABLET;
			match->device = tablet->device;
			matches++;
		}
	}

	struct sweets_tablet_pad *tablet_pad;
	wl_list_for_each (tablet_pad, &compositor->seat->tablet_pads, link) {
		if (contains_casefold(tablet_pad->device->name, substring)) {
			match->kind = SWEETS_IPC_INPUT_TABLET_PAD;
			match->device = tablet_pad->device;
			matches++;
		}
	}

	struct sweets_switch *input_switch;
	wl_list_for_each (input_switch, &compositor->seat->switches, link) {
		if (contains_casefold(input_switch->device->name, substring)) {
			match->kind = SWEETS_IPC_INPUT_SWITCH;
			match->device = input_switch->device;
			matches++;
		}
	}
	return matches == 0   ? SWEETS_IPC_INPUT_MATCH_NONE
	       : matches == 1 ? SWEETS_IPC_INPUT_MATCH_ONE
			      : SWEETS_IPC_INPUT_MATCH_MULTIPLE;
}

struct libinput_device *sweets_ipc_input_libinput_handle(
	struct wlr_input_device *device) {
	return wlr_input_device_is_libinput(device)
		       ? wlr_libinput_get_device_handle(device)
		       : NULL;
}
