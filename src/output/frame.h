#ifndef SWEETS_OUTPUT_FRAME_H
#define SWEETS_OUTPUT_FRAME_H

struct wl_listener;

void sweets_output_handle_frame(struct wl_listener *listener, void *data);

#endif
