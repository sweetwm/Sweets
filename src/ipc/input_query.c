#include "ipc/query.h"

#include <libinput.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <wlr/backend/libinput.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>

#include "compositor.h"
#include "input/input.h"

static const char *bool_str(bool value) {
	return value ? "true" : "false";
}

static void print_quoted(FILE *out, const char *value) {
	fputc('"', out);
	if (value != NULL) {
		for (const char *c = value; *c != '\0'; c++) {
			if (*c == '"' || *c == '\\') {
				fputc('\\', out);
				fputc(*c, out);
			} else if (*c == '\n') {
				fputs("\\n", out);
			} else if (*c == '\r') {
				fputs("\\r", out);
			} else if (*c == '\t') {
				fputs("\\t", out);
			} else {
				fputc(*c, out);
			}
		}
	}
	fputc('"', out);
}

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

static struct libinput_device *libinput_handle(
	struct wlr_input_device *device) {
	return wlr_input_device_is_libinput(device)
		       ? wlr_libinput_get_device_handle(device)
		       : NULL;
}

static const char *accel_profile_name(
	enum libinput_config_accel_profile value) {
	if (value == LIBINPUT_CONFIG_ACCEL_PROFILE_FLAT) {
		return "flat";
	}
	if (value == LIBINPUT_CONFIG_ACCEL_PROFILE_ADAPTIVE) {
		return "adaptive";
	}
	if (value == LIBINPUT_CONFIG_ACCEL_PROFILE_CUSTOM) {
		return "custom";
	}
	return "none";
}

static const char *pointer_type(struct wlr_input_device *device) {
	struct libinput_device *libinput_device = libinput_handle(device);
	if (libinput_device == NULL ||
		!libinput_device_has_capability(
			libinput_device, LIBINPUT_DEVICE_CAP_POINTER)) {
		return "pointer";
	}
	return libinput_device_config_tap_get_finger_count(libinput_device) > 0
		       ? "touchpad"
		       : "mouse";
}

static void print_input_line(FILE *out, const char *kind, const char *name,
	const char *type, bool libinput) {
	fprintf(out, "input %s", kind);
	if (type != NULL) {
		fprintf(out, " type=%s", type);
	}
	fprintf(out, " libinput=%s name=", bool_str(libinput));
	print_quoted(out, name);
	fputc('\n', out);
}

static void print_bool_setting(
	FILE *out, const char *key, bool supported, bool current, bool def) {
	fprintf(out, "%s supported=%s", key, bool_str(supported));
	if (supported) {
		fprintf(out, " current=%s default=%s", bool_str(current),
			bool_str(def));
	}
	fputc('\n', out);
}

static void print_libinput_metadata(FILE *out, struct libinput_device *device) {
	fprintf(out, "sysname %s\n", libinput_device_get_sysname(device));
	fprintf(out, "id bus=0x%04x vendor=0x%04x product=0x%04x\n",
		libinput_device_get_id_bustype(device),
		libinput_device_get_id_vendor(device),
		libinput_device_get_id_product(device));
	const char *output = libinput_device_get_output_name(device);
	if (output != NULL) {
		fprintf(out, "mapped_output %s\n", output);
	}
}

static void print_tap_settings(FILE *out, struct libinput_device *device) {
	int fingers = libinput_device_config_tap_get_finger_count(device);
	fprintf(out, "tap_fingers %d\n", fingers);
	print_bool_setting(out, "tap", fingers > 0,
		libinput_device_config_tap_get_enabled(device) ==
			LIBINPUT_CONFIG_TAP_ENABLED,
		libinput_device_config_tap_get_default_enabled(device) ==
			LIBINPUT_CONFIG_TAP_ENABLED);
	print_bool_setting(out, "tap_drag", fingers > 0,
		libinput_device_config_tap_get_drag_enabled(device) ==
			LIBINPUT_CONFIG_DRAG_ENABLED,
		libinput_device_config_tap_get_default_drag_enabled(device) ==
			LIBINPUT_CONFIG_DRAG_ENABLED);
	print_bool_setting(out, "tap_drag_lock", fingers > 0,
		libinput_device_config_tap_get_drag_lock_enabled(device) !=
			LIBINPUT_CONFIG_DRAG_LOCK_DISABLED,
		libinput_device_config_tap_get_default_drag_lock_enabled(
			device) != LIBINPUT_CONFIG_DRAG_LOCK_DISABLED);
}

static void print_scroll_settings(FILE *out, struct libinput_device *device) {
	bool natural = libinput_device_config_scroll_has_natural_scroll(device);
	print_bool_setting(out, "natural_scroll", natural,
		libinput_device_config_scroll_get_natural_scroll_enabled(
			device),
		libinput_device_config_scroll_get_default_natural_scroll_enabled(
			device));
}

static void print_button_settings(FILE *out, struct libinput_device *device) {
	bool left = libinput_device_config_left_handed_is_available(device);
	print_bool_setting(out, "left_handed", left,
		libinput_device_config_left_handed_get(device),
		libinput_device_config_left_handed_get_default(device));
	bool middle =
		libinput_device_config_middle_emulation_is_available(device);
	print_bool_setting(out, "middle_emulation", middle,
		libinput_device_config_middle_emulation_get_enabled(device) ==
			LIBINPUT_CONFIG_MIDDLE_EMULATION_ENABLED,
		libinput_device_config_middle_emulation_get_default_enabled(
			device) == LIBINPUT_CONFIG_MIDDLE_EMULATION_ENABLED);
}

static void print_dwt_settings(FILE *out, struct libinput_device *device) {
	bool dwt = libinput_device_config_dwt_is_available(device);
	print_bool_setting(out, "disable_while_typing", dwt,
		libinput_device_config_dwt_get_enabled(device) ==
			LIBINPUT_CONFIG_DWT_ENABLED,
		libinput_device_config_dwt_get_default_enabled(device) ==
			LIBINPUT_CONFIG_DWT_ENABLED);
}

static void print_accel_settings(FILE *out, struct libinput_device *device) {
	bool accel = libinput_device_config_accel_is_available(device);
	fprintf(out, "accel supported=%s", bool_str(accel));
	if (accel) {
		fprintf(out, " current=%.3f default=%.3f\n",
			libinput_device_config_accel_get_speed(device),
			libinput_device_config_accel_get_default_speed(device));
		uint32_t profiles =
			libinput_device_config_accel_get_profiles(device);
		fprintf(out, "accel_profiles");
		if (profiles & LIBINPUT_CONFIG_ACCEL_PROFILE_FLAT) {
			fprintf(out, " flat");
		}
		if (profiles & LIBINPUT_CONFIG_ACCEL_PROFILE_ADAPTIVE) {
			fprintf(out, " adaptive");
		}
		if (profiles & LIBINPUT_CONFIG_ACCEL_PROFILE_CUSTOM) {
			fprintf(out, " custom");
		}
		fputc('\n', out);
		fprintf(out, "accel_profile current=%s default=%s\n",
			accel_profile_name(
				libinput_device_config_accel_get_profile(
					device)),
			accel_profile_name(
				libinput_device_config_accel_get_default_profile(
					device)));
	} else {
		fputc('\n', out);
	}
}

static void print_input_detail(FILE *out, const char *kind,
	struct wlr_input_device *device,
	struct libinput_device *libinput_device) {
	fprintf(out, "OK\n");
	fprintf(out, "kind %s\n", kind);
	if (strcmp(kind, "pointer") == 0) {
		fprintf(out, "type %s\n", pointer_type(device));
	}
	fprintf(out, "name ");
	print_quoted(out, device->name);
	fputc('\n', out);
	fprintf(out, "libinput %s\n", bool_str(libinput_device != NULL));
	if (libinput_device == NULL) {
		return;
	}

	print_libinput_metadata(out, libinput_device);
	if (strcmp(kind, "pointer") != 0) {
		return;
	}
	print_tap_settings(out, libinput_device);
	print_scroll_settings(out, libinput_device);
	print_button_settings(out, libinput_device);
	print_dwt_settings(out, libinput_device);
	print_accel_settings(out, libinput_device);
}

void sweets_ipc_query_inputs(struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n");
	if (compositor->seat == NULL) {
		return;
	}

	struct sweets_keyboard *keyboard;
	wl_list_for_each (keyboard, &compositor->seat->keyboards, link) {
		struct wlr_input_device *device = &keyboard->wlr_keyboard->base;
		print_input_line(out, "keyboard", device->name, NULL,
			wlr_input_device_is_libinput(device));
	}

	struct sweets_pointer *pointer;
	wl_list_for_each (pointer, &compositor->seat->pointers, link) {
		print_input_line(out, "pointer", pointer->device->name,
			pointer_type(pointer->device),
			wlr_input_device_is_libinput(pointer->device));
	}
}

void sweets_ipc_query_input(
	struct sweets_compositor *compositor, const char *match, FILE *out) {
	if (match == NULL || match[0] == '\0') {
		fprintf(out, "ERR input requires a name substring\n");
		return;
	}
	if (compositor->seat == NULL) {
		fprintf(out, "ERR no input devices\n");
		return;
	}

	const char *kind = NULL;
	struct wlr_input_device *found = NULL;
	unsigned int matches = 0;

	struct sweets_keyboard *keyboard;
	wl_list_for_each (keyboard, &compositor->seat->keyboards, link) {
		struct wlr_input_device *device = &keyboard->wlr_keyboard->base;
		if (contains_casefold(device->name, match)) {
			kind = "keyboard";
			found = device;
			matches++;
		}
	}

	struct sweets_pointer *pointer;
	wl_list_for_each (pointer, &compositor->seat->pointers, link) {
		if (contains_casefold(pointer->device->name, match)) {
			kind = "pointer";
			found = pointer->device;
			matches++;
		}
	}

	if (matches == 0) {
		fprintf(out, "ERR no input matching '%s'\n", match);
		return;
	}
	if (matches > 1) {
		fprintf(out,
			"ERR multiple inputs match '%s'; use a more specific "
			"substring\n",
			match);
		return;
	}

	print_input_detail(out, kind, found, libinput_handle(found));
}
