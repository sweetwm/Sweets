#ifndef SWEETS_OUTPUT_H
#define SWEETS_OUTPUT_H

#include <wayland-server-core.h>

struct sweets_server;

// A single connected output (monitor) and its scene/frame wiring
struct sweets_output {
	struct wl_list link; // sweets_server.outputs
	struct sweets_server *server;
	struct wlr_output *wlr_output;
	struct wlr_scene_output *scene_output;

	struct wl_listener frame;
	struct wl_listener request_state;
	struct wl_listener destroy;
};

// Initialize the output list and start listening for new outputs
void sweets_output_init(struct sweets_server *server);

#endif
