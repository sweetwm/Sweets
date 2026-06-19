#include "ipc/input_match.h"

#include <stdbool.h>
#include <stddef.h>
#include <string.h>
#include <strings.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>

#include "compositor.h"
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
	return kind == SWEETS_IPC_INPUT_KEYBOARD ? "keyboard" : "pointer";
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
	return matches == 0   ? SWEETS_IPC_INPUT_MATCH_NONE
	       : matches == 1 ? SWEETS_IPC_INPUT_MATCH_ONE
			      : SWEETS_IPC_INPUT_MATCH_MULTIPLE;
}
