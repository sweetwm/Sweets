#ifndef SWEETS_OUTPUT_H
#define SWEETS_OUTPUT_H

#include <wayland-server-core.h>
#include <wlr/util/box.h>

#include "sweets/workspace.h"

struct sweets_server;

// A single connected output (monitor) and its scene/frame wiring. Each output
// owns its own set of workspaces; only the active one is shown
struct sweets_output {
	struct wl_list link; // sweets_server.outputs
	struct sweets_server *server;
	struct wlr_output *wlr_output;
	struct wlr_scene_output *scene_output;

	struct sweets_workspace workspaces[SWEETS_WORKSPACE_COUNT];
	int active_workspace;

	struct wl_list layer_surfaces; // sweets_layer_surface.link
	struct wlr_box usable_area;    // full box minus exclusive layer zones

	struct wl_listener frame;
	struct wl_listener request_state;
	struct wl_listener destroy;
};

// Initialize the output list and start listening for new outputs
void sweets_output_init(struct sweets_server *server);

#endif
