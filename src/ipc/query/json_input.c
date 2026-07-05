#include <libinput.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <wlr/backend/libinput.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "ipc/input/match.h"
#include "ipc/query/json.h"
#include "util/json.h"

static const char *jbool(bool value) {
	return value ? "true" : "false";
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

static void json_device(FILE *out, bool *first, const char *kind,
	const char *name, const char *type, bool libinput) {
	fprintf(out, "%s{\"kind\":", *first ? "" : ",");
	*first = false;
	sweets_json_write_string(out, kind);
	if (type != NULL) {
		fprintf(out, ",\"type\":");
		sweets_json_write_string(out, type);
	}
	fprintf(out, ",\"name\":");
	sweets_json_write_string(out, name);
	fprintf(out, ",\"libinput\":%s}", jbool(libinput));
}

static void json_bool_setting(
	FILE *out, const char *key, bool supported, bool current, bool def) {
	fprintf(out, ",\"%s\":{\"supported\":%s", key, jbool(supported));
	if (supported) {
		fprintf(out, ",\"current\":%s,\"default\":%s", jbool(current),
			jbool(def));
	}
	fprintf(out, "}");
}

static void json_tap(FILE *out, struct libinput_device *device) {
	int fingers = libinput_device_config_tap_get_finger_count(device);
	fprintf(out, ",\"tap_fingers\":%d", fingers);
	json_bool_setting(out, "tap", fingers > 0,
		libinput_device_config_tap_get_enabled(device) ==
			LIBINPUT_CONFIG_TAP_ENABLED,
		libinput_device_config_tap_get_default_enabled(device) ==
			LIBINPUT_CONFIG_TAP_ENABLED);
	json_bool_setting(out, "tap_drag", fingers > 0,
		libinput_device_config_tap_get_drag_enabled(device) ==
			LIBINPUT_CONFIG_DRAG_ENABLED,
		libinput_device_config_tap_get_default_drag_enabled(device) ==
			LIBINPUT_CONFIG_DRAG_ENABLED);
	json_bool_setting(out, "tap_drag_lock", fingers > 0,
		libinput_device_config_tap_get_drag_lock_enabled(device) !=
			LIBINPUT_CONFIG_DRAG_LOCK_DISABLED,
		libinput_device_config_tap_get_default_drag_lock_enabled(
			device) != LIBINPUT_CONFIG_DRAG_LOCK_DISABLED);
}

static void json_toggles(FILE *out, struct libinput_device *device) {
	bool natural = libinput_device_config_scroll_has_natural_scroll(device);
	json_bool_setting(out, "natural_scroll", natural,
		libinput_device_config_scroll_get_natural_scroll_enabled(
			device),
		libinput_device_config_scroll_get_default_natural_scroll_enabled(
			device));
	bool left = libinput_device_config_left_handed_is_available(device);
	json_bool_setting(out, "left_handed", left,
		libinput_device_config_left_handed_get(device),
		libinput_device_config_left_handed_get_default(device));
	bool middle =
		libinput_device_config_middle_emulation_is_available(device);
	json_bool_setting(out, "middle_emulation", middle,
		libinput_device_config_middle_emulation_get_enabled(device) ==
			LIBINPUT_CONFIG_MIDDLE_EMULATION_ENABLED,
		libinput_device_config_middle_emulation_get_default_enabled(
			device) == LIBINPUT_CONFIG_MIDDLE_EMULATION_ENABLED);
	bool dwt = libinput_device_config_dwt_is_available(device);
	json_bool_setting(out, "disable_while_typing", dwt,
		libinput_device_config_dwt_get_enabled(device) ==
			LIBINPUT_CONFIG_DWT_ENABLED,
		libinput_device_config_dwt_get_default_enabled(device) ==
			LIBINPUT_CONFIG_DWT_ENABLED);
}

static void json_accel(FILE *out, struct libinput_device *device) {
	bool accel = libinput_device_config_accel_is_available(device);
	fprintf(out, ",\"accel\":{\"supported\":%s", jbool(accel));
	if (accel) {
		fprintf(out,
			",\"current\":%.3f,\"default\":%.3f,\"profiles\":[",
			libinput_device_config_accel_get_speed(device),
			libinput_device_config_accel_get_default_speed(device));
		uint32_t profiles =
			libinput_device_config_accel_get_profiles(device);
		bool first = true;
		if (profiles & LIBINPUT_CONFIG_ACCEL_PROFILE_FLAT) {
			fprintf(out, "\"flat\"");
			first = false;
		}
		if (profiles & LIBINPUT_CONFIG_ACCEL_PROFILE_ADAPTIVE) {
			fprintf(out, "%s\"adaptive\"", first ? "" : ",");
			first = false;
		}
		if (profiles & LIBINPUT_CONFIG_ACCEL_PROFILE_CUSTOM) {
			fprintf(out, "%s\"custom\"", first ? "" : ",");
		}
		fprintf(out, "],\"profile\":{\"current\":");
		sweets_json_write_string(
			out, accel_profile_name(
				     libinput_device_config_accel_get_profile(
					     device)));
		fprintf(out, ",\"default\":");
		sweets_json_write_string(out,
			accel_profile_name(
				libinput_device_config_accel_get_default_profile(
					device)));
		fprintf(out, "}");
	}
	fprintf(out, "}");
}

static void json_detail(FILE *out, const char *kind,
	struct wlr_input_device *device,
	struct libinput_device *libinput_device) {
	bool pointer = strcmp(kind, "pointer") == 0;
	fprintf(out, "OK\n{\"kind\":");
	sweets_json_write_string(out, kind);
	if (pointer) {
		fprintf(out, ",\"type\":");
		sweets_json_write_string(out, pointer_type(device));
	}
	fprintf(out, ",\"name\":");
	sweets_json_write_string(out, device->name);
	fprintf(out, ",\"libinput\":%s", jbool(libinput_device != NULL));
	if (libinput_device == NULL) {
		fprintf(out, "}\n");
		return;
	}

	fprintf(out, ",\"sysname\":");
	sweets_json_write_string(
		out, libinput_device_get_sysname(libinput_device));
	fprintf(out,
		",\"id\":{\"bus\":\"0x%04x\",\"vendor\":\"0x%04x\","
		"\"product\":\"0x%04x\"}",
		libinput_device_get_id_bustype(libinput_device),
		libinput_device_get_id_vendor(libinput_device),
		libinput_device_get_id_product(libinput_device));
	fprintf(out, ",\"mapped_output\":");
	const char *mapped = libinput_device_get_output_name(libinput_device);
	if (mapped != NULL) {
		sweets_json_write_string(out, mapped);
	} else {
		fprintf(out, "null");
	}
	if (!pointer) {
		fprintf(out, "}\n");
		return;
	}
	json_tap(out, libinput_device);
	json_toggles(out, libinput_device);
	json_accel(out, libinput_device);
	fprintf(out, "}\n");
}

void sweets_ipc_json_inputs(struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n[");
	if (compositor->seat == NULL) {
		fprintf(out, "]\n");
		return;
	}
	bool first = true;

	struct sweets_keyboard *keyboard;
	wl_list_for_each (keyboard, &compositor->seat->keyboards, link) {
		struct wlr_input_device *device = &keyboard->wlr_keyboard->base;
		json_device(out, &first, "keyboard", device->name, NULL,
			wlr_input_device_is_libinput(device));
	}
	struct sweets_pointer *pointer;
	wl_list_for_each (pointer, &compositor->seat->pointers, link) {
		json_device(out, &first, "pointer", pointer->device->name,
			pointer_type(pointer->device),
			wlr_input_device_is_libinput(pointer->device));
	}
	struct sweets_touch *touch;
	wl_list_for_each (touch, &compositor->seat->touches, link) {
		json_device(out, &first, "touch", touch->device->name, NULL,
			wlr_input_device_is_libinput(touch->device));
	}
	struct sweets_tablet *tablet;
	wl_list_for_each (tablet, &compositor->seat->tablets, link) {
		json_device(out, &first, "tablet", tablet->device->name, NULL,
			wlr_input_device_is_libinput(tablet->device));
	}
	struct sweets_tablet_pad *tablet_pad;
	wl_list_for_each (tablet_pad, &compositor->seat->tablet_pads, link) {
		json_device(out, &first, "tablet_pad", tablet_pad->device->name,
			NULL, wlr_input_device_is_libinput(tablet_pad->device));
	}
	struct sweets_switch *input_switch;
	wl_list_for_each (input_switch, &compositor->seat->switches, link) {
		json_device(out, &first, "switch", input_switch->device->name,
			NULL,
			wlr_input_device_is_libinput(input_switch->device));
	}
	fprintf(out, "]\n");
}

void sweets_ipc_json_input(
	struct sweets_compositor *compositor, const char *match, FILE *out) {
	if (match == NULL || match[0] == '\0') {
		fprintf(out, "ERR input requires a name substring\n");
		return;
	}
	if (compositor->seat == NULL) {
		fprintf(out, "ERR no input devices\n");
		return;
	}
	struct sweets_ipc_input_match found = {0};
	enum sweets_ipc_input_match_status status =
		sweets_ipc_find_input(compositor, match, &found);
	if (status == SWEETS_IPC_INPUT_MATCH_NONE) {
		fprintf(out, "ERR no input matching '%s'\n", match);
		return;
	}
	if (status == SWEETS_IPC_INPUT_MATCH_MULTIPLE) {
		fprintf(out,
			"ERR multiple inputs match '%s'; use a more specific "
			"substring\n",
			match);
		return;
	}
	json_detail(out, sweets_ipc_input_kind_name(found.kind), found.device,
		libinput_handle(found.device));
}
