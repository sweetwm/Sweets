#ifndef SWEETS_INPUT_LIBINPUT_CONFIG_H
#define SWEETS_INPUT_LIBINPUT_CONFIG_H

struct sweets_compositor;
struct sweets_input_config;
struct sweets_seat;
struct wlr_input_device;
struct libinput_device;

enum sweets_libinput_runtime_status {
	SWEETS_LIBINPUT_RUNTIME_OK,
	SWEETS_LIBINPUT_RUNTIME_NOT_POINTER,
	SWEETS_LIBINPUT_RUNTIME_UNKNOWN_SETTING,
	SWEETS_LIBINPUT_RUNTIME_INVALID_VALUE,
	SWEETS_LIBINPUT_RUNTIME_UNSUPPORTED,
};

void sweets_libinput_configure_device(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_libinput_apply_config(struct sweets_compositor *compositor);
void sweets_libinput_apply_settings(struct libinput_device *device,
	const struct sweets_input_config *config);
enum sweets_libinput_runtime_status sweets_libinput_set_runtime_option(
	struct wlr_input_device *device, const char *setting,
	const char *value);

#endif
