#ifndef SWEETS_INPUT_LIBINPUT_CONFIG_H
#define SWEETS_INPUT_LIBINPUT_CONFIG_H

struct sweets_compositor;
struct sweets_seat;
struct wlr_input_device;

void sweets_libinput_configure_device(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_libinput_apply_config(struct sweets_compositor *compositor);

#endif
