#include "input/libinput_config.h"

#include <libinput.h>
#include <stdbool.h>
#include <string.h>
#include <strings.h>
#include <wlr/backend/libinput.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"

static enum libinput_config_tap_state tap_state(bool enabled) {
	return enabled ? LIBINPUT_CONFIG_TAP_ENABLED
		       : LIBINPUT_CONFIG_TAP_DISABLED;
}

static enum libinput_config_drag_state drag_state(bool enabled) {
	return enabled ? LIBINPUT_CONFIG_DRAG_ENABLED
		       : LIBINPUT_CONFIG_DRAG_DISABLED;
}

static enum libinput_config_drag_lock_state drag_lock_state(bool enabled) {
	return enabled ? LIBINPUT_CONFIG_DRAG_LOCK_ENABLED
		       : LIBINPUT_CONFIG_DRAG_LOCK_DISABLED;
}

static enum libinput_config_middle_emulation_state middle_state(bool enabled) {
	return enabled ? LIBINPUT_CONFIG_MIDDLE_EMULATION_ENABLED
		       : LIBINPUT_CONFIG_MIDDLE_EMULATION_DISABLED;
}

static enum libinput_config_dwt_state dwt_state(bool enabled) {
	return enabled ? LIBINPUT_CONFIG_DWT_ENABLED
		       : LIBINPUT_CONFIG_DWT_DISABLED;
}

static void log_status(struct libinput_device *device, const char *name,
	enum libinput_config_status status) {
	if (status == LIBINPUT_CONFIG_STATUS_SUCCESS) {
		return;
	}
	wlr_log(WLR_DEBUG, "libinput %s rejected for %s: %s", name,
		libinput_device_get_name(device),
		libinput_config_status_to_str(status));
}

static void set_tap(struct libinput_device *device, bool enabled) {
	if (libinput_device_config_tap_get_finger_count(device) <= 0) {
		return;
	}
	log_status(device, "tap",
		libinput_device_config_tap_set_enabled(
			device, tap_state(enabled)));
}

static void set_tap_drag(struct libinput_device *device, bool enabled) {
	if (libinput_device_config_tap_get_finger_count(device) <= 0) {
		return;
	}
	log_status(device, "tap_drag",
		libinput_device_config_tap_set_drag_enabled(
			device, drag_state(enabled)));
}

static void set_tap_drag_lock(struct libinput_device *device, bool enabled) {
	if (libinput_device_config_tap_get_finger_count(device) <= 0) {
		return;
	}
	log_status(device, "tap_drag_lock",
		libinput_device_config_tap_set_drag_lock_enabled(
			device, drag_lock_state(enabled)));
}

static void set_natural_scroll(struct libinput_device *device, bool enabled) {
	if (!libinput_device_config_scroll_has_natural_scroll(device)) {
		return;
	}
	log_status(device, "natural_scroll",
		libinput_device_config_scroll_set_natural_scroll_enabled(
			device, enabled));
}

static void set_left_handed(struct libinput_device *device, bool enabled) {
	if (!libinput_device_config_left_handed_is_available(device)) {
		return;
	}
	log_status(device, "left_handed",
		libinput_device_config_left_handed_set(device, enabled));
}

static void set_middle_emulation(struct libinput_device *device, bool enabled) {
	if (!libinput_device_config_middle_emulation_is_available(device)) {
		return;
	}
	log_status(device, "middle_emulation",
		libinput_device_config_middle_emulation_set_enabled(
			device, middle_state(enabled)));
}

static void set_disable_while_typing(
	struct libinput_device *device, bool enabled) {
	if (!libinput_device_config_dwt_is_available(device)) {
		return;
	}
	log_status(device, "disable_while_typing",
		libinput_device_config_dwt_set_enabled(
			device, dwt_state(enabled)));
}

static void set_accel_speed(struct libinput_device *device, double speed) {
	if (!libinput_device_config_accel_is_available(device)) {
		return;
	}
	log_status(device, "accel_speed",
		libinput_device_config_accel_set_speed(device, speed));
}

static void set_libinput_accel_profile(struct libinput_device *device,
	enum libinput_config_accel_profile profile) {
	if (!libinput_device_config_accel_is_available(device)) {
		return;
	}

	if (!(libinput_device_config_accel_get_profiles(device) & profile)) {
		return;
	}
	log_status(device, "accel_profile",
		libinput_device_config_accel_set_profile(device, profile));
}

static void set_accel_profile(struct libinput_device *device,
	enum sweets_input_accel_profile profile) {
	enum libinput_config_accel_profile libinput_profile =
		profile == SWEETS_INPUT_ACCEL_FLAT
			? LIBINPUT_CONFIG_ACCEL_PROFILE_FLAT
			: LIBINPUT_CONFIG_ACCEL_PROFILE_ADAPTIVE;
	set_libinput_accel_profile(device, libinput_profile);
}

static void reset_device(struct libinput_device *device) {
	if (libinput_device_config_tap_get_finger_count(device) > 0) {
		set_tap(device, libinput_device_config_tap_get_default_enabled(
					device) == LIBINPUT_CONFIG_TAP_ENABLED);
		set_tap_drag(device,
			libinput_device_config_tap_get_default_drag_enabled(
				device) == LIBINPUT_CONFIG_DRAG_ENABLED);
		set_tap_drag_lock(device,
			libinput_device_config_tap_get_default_drag_lock_enabled(
				device) == LIBINPUT_CONFIG_DRAG_LOCK_ENABLED);
	}
	if (libinput_device_config_scroll_has_natural_scroll(device)) {
		set_natural_scroll(device,
			libinput_device_config_scroll_get_default_natural_scroll_enabled(
				device));
	}
	if (libinput_device_config_left_handed_is_available(device)) {
		set_left_handed(device,
			libinput_device_config_left_handed_get_default(device));
	}
	if (libinput_device_config_middle_emulation_is_available(device)) {
		set_middle_emulation(device,
			libinput_device_config_middle_emulation_get_default_enabled(
				device) ==
				LIBINPUT_CONFIG_MIDDLE_EMULATION_ENABLED);
	}
	if (libinput_device_config_dwt_is_available(device)) {
		set_disable_while_typing(
			device, libinput_device_config_dwt_get_default_enabled(
					device) == LIBINPUT_CONFIG_DWT_ENABLED);
	}
	if (libinput_device_config_accel_is_available(device)) {
		set_accel_speed(device,
			libinput_device_config_accel_get_default_speed(device));
		set_libinput_accel_profile(device,
			libinput_device_config_accel_get_default_profile(
				device));
	}
}

void sweets_libinput_apply_settings(struct libinput_device *device,
	const struct sweets_input_config *config) {
	if (config->tap.configured) {
		set_tap(device, config->tap.value);
	}
	if (config->tap_drag.configured) {
		set_tap_drag(device, config->tap_drag.value);
	}
	if (config->tap_drag_lock.configured) {
		set_tap_drag_lock(device, config->tap_drag_lock.value);
	}
	if (config->natural_scroll.configured) {
		set_natural_scroll(device, config->natural_scroll.value);
	}
	if (config->left_handed.configured) {
		set_left_handed(device, config->left_handed.value);
	}
	if (config->middle_emulation.configured) {
		set_middle_emulation(device, config->middle_emulation.value);
	}
	if (config->disable_while_typing.configured) {
		set_disable_while_typing(
			device, config->disable_while_typing.value);
	}
	if (config->has_accel_speed) {
		set_accel_speed(device, config->accel_speed);
	}
	if (config->accel_profile != SWEETS_INPUT_ACCEL_UNSET) {
		set_accel_profile(device, config->accel_profile);
	}
}

static bool is_touchpad(struct libinput_device *device) {
	return libinput_device_config_tap_get_finger_count(device) > 0;
}

static bool contains_casefold(const char *haystack, const char *needle) {
	size_t needle_len = strlen(needle);
	if (needle_len == 0) {
		return true;
	}
	for (const char *scan = haystack; *scan != '\0'; scan++) {
		if (strncasecmp(scan, needle, needle_len) == 0) {
			return true;
		}
	}
	return false;
}

static bool rule_matches(
	struct libinput_device *device, const struct sweets_input_rule *rule) {
	bool touchpad = is_touchpad(device);
	switch (rule->match) {
	case SWEETS_INPUT_MATCH_POINTER:
		return true;
	case SWEETS_INPUT_MATCH_TOUCHPAD:
		return touchpad;
	case SWEETS_INPUT_MATCH_MOUSE:
		return !touchpad;
	case SWEETS_INPUT_MATCH_NAME:
		return contains_casefold(
			libinput_device_get_name(device), rule->name);
	}
	return false;
}

void sweets_libinput_configure_device(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	if (seat == NULL || device == NULL ||
		!wlr_input_device_is_libinput(device)) {
		return;
	}

	struct libinput_device *libinput_device =
		wlr_libinput_get_device_handle(device);
	if (!libinput_device_has_capability(
		    libinput_device, LIBINPUT_DEVICE_CAP_POINTER)) {
		return;
	}

	const struct sweets_config *config = seat->compositor->config;
	reset_device(libinput_device);
	sweets_libinput_apply_settings(libinput_device, &config->input);
	for (size_t i = 0; i < config->input_rule_count; i++) {
		const struct sweets_input_rule *rule = &config->input_rules[i];
		if (rule_matches(libinput_device, rule)) {
			sweets_libinput_apply_settings(
				libinput_device, &rule->settings);
		}
	}
}

void sweets_libinput_apply_config(struct sweets_compositor *compositor) {
	if (compositor->seat == NULL) {
		return;
	}
	struct sweets_pointer *pointer;
	wl_list_for_each (pointer, &compositor->seat->pointers, link) {
		sweets_libinput_configure_device(
			compositor->seat, pointer->device);
	}
}
