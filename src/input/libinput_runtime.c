#include "input/libinput_config.h"

#include <errno.h>
#include <math.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <wlr/backend/libinput.h>
#include <wlr/types/wlr_input_device.h>

#include "config/config.h"

static bool parse_bool(const char *value, bool *parsed) {
	if (strcmp(value, "true") == 0 || strcmp(value, "on") == 0) {
		*parsed = true;
		return true;
	}
	if (strcmp(value, "false") == 0 || strcmp(value, "off") == 0) {
		*parsed = false;
		return true;
	}
	return false;
}

static bool parse_accel_speed(const char *value, double *speed) {
	errno = 0;
	char *end = NULL;
	double parsed = strtod(value, &end);
	if (errno != 0 || end == value || *end != '\0' || !isfinite(parsed) ||
		parsed < -1.0 || parsed > 1.0) {
		return false;
	}
	*speed = parsed;
	return true;
}

static enum sweets_libinput_runtime_status set_bool_option(const char *value,
	bool supported, struct sweets_optional_bool *setting) {
	if (!supported) {
		return SWEETS_LIBINPUT_RUNTIME_UNSUPPORTED;
	}
	if (!parse_bool(value, &setting->value)) {
		return SWEETS_LIBINPUT_RUNTIME_INVALID_VALUE;
	}
	setting->configured = true;
	return SWEETS_LIBINPUT_RUNTIME_OK;
}

enum sweets_libinput_runtime_status sweets_libinput_set_runtime_option(
	struct wlr_input_device *device, const char *setting,
	const char *value) {
	if (device == NULL || setting == NULL || value == NULL ||
		!wlr_input_device_is_libinput(device)) {
		return SWEETS_LIBINPUT_RUNTIME_NOT_POINTER;
	}
	struct libinput_device *libinput_device =
		wlr_libinput_get_device_handle(device);
	if (!libinput_device_has_capability(
		    libinput_device, LIBINPUT_DEVICE_CAP_POINTER)) {
		return SWEETS_LIBINPUT_RUNTIME_NOT_POINTER;
	}

	struct sweets_input_config config = {0};
	enum sweets_libinput_runtime_status status;
	if (strcmp(setting, "tap") == 0) {
		status = set_bool_option(value,
			libinput_device_config_tap_get_finger_count(
				libinput_device) > 0,
			&config.tap);
	} else if (strcmp(setting, "tap_drag") == 0) {
		status = set_bool_option(value,
			libinput_device_config_tap_get_finger_count(
				libinput_device) > 0,
			&config.tap_drag);
	} else if (strcmp(setting, "tap_drag_lock") == 0) {
		status = set_bool_option(value,
			libinput_device_config_tap_get_finger_count(
				libinput_device) > 0,
			&config.tap_drag_lock);
	} else if (strcmp(setting, "natural_scroll") == 0) {
		status = set_bool_option(value,
			libinput_device_config_scroll_has_natural_scroll(
				libinput_device),
			&config.natural_scroll);
	} else if (strcmp(setting, "left_handed") == 0) {
		status = set_bool_option(value,
			libinput_device_config_left_handed_is_available(
				libinput_device),
			&config.left_handed);
	} else if (strcmp(setting, "middle_emulation") == 0) {
		status = set_bool_option(value,
			libinput_device_config_middle_emulation_is_available(
				libinput_device),
			&config.middle_emulation);
	} else if (strcmp(setting, "disable_while_typing") == 0) {
		status = set_bool_option(value,
			libinput_device_config_dwt_is_available(
				libinput_device),
			&config.disable_while_typing);
	} else if (strcmp(setting, "accel_speed") == 0) {
		if (!libinput_device_config_accel_is_available(
			    libinput_device)) {
			return SWEETS_LIBINPUT_RUNTIME_UNSUPPORTED;
		}
		if (!parse_accel_speed(value, &config.accel_speed)) {
			return SWEETS_LIBINPUT_RUNTIME_INVALID_VALUE;
		}
		config.has_accel_speed = true;
		status = SWEETS_LIBINPUT_RUNTIME_OK;
	} else if (strcmp(setting, "accel_profile") == 0) {
		if (strcmp(value, "adaptive") == 0) {
			config.accel_profile = SWEETS_INPUT_ACCEL_ADAPTIVE;
		} else if (strcmp(value, "flat") == 0) {
			config.accel_profile = SWEETS_INPUT_ACCEL_FLAT;
		} else {
			return SWEETS_LIBINPUT_RUNTIME_INVALID_VALUE;
		}
		enum libinput_config_accel_profile profile =
			config.accel_profile == SWEETS_INPUT_ACCEL_FLAT
				? LIBINPUT_CONFIG_ACCEL_PROFILE_FLAT
				: LIBINPUT_CONFIG_ACCEL_PROFILE_ADAPTIVE;
		if (!libinput_device_config_accel_is_available(
			    libinput_device) ||
			!(libinput_device_config_accel_get_profiles(
				  libinput_device) &
				profile)) {
			return SWEETS_LIBINPUT_RUNTIME_UNSUPPORTED;
		}
		status = SWEETS_LIBINPUT_RUNTIME_OK;
	} else {
		return SWEETS_LIBINPUT_RUNTIME_UNKNOWN_SETTING;
	}
	if (status != SWEETS_LIBINPUT_RUNTIME_OK) {
		return status;
	}

	sweets_libinput_apply_settings(libinput_device, &config);
	return SWEETS_LIBINPUT_RUNTIME_OK;
}
