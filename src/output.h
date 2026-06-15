#ifndef SWEETS_OUTPUT_H
#define SWEETS_OUTPUT_H

#include <wayland-server-core.h>
#include <wlr/util/box.h>

#include "workspace/workspace.h"

struct sweets_compositor;

// A connected output (monitor). Owns its workspaces; only the active is shown
struct sweets_output {
	struct wl_list link; // sweets_compositor.outputs
	struct sweets_compositor *compositor;
	struct wlr_output *wlr_output;
	struct wlr_scene_output *scene_output;

	struct sweets_workspace workspaces[SWEETS_WORKSPACE_COUNT];
	int active_workspace;
	double master_percent; // master-column width %, adjustable by resize

	struct wl_list layer_surfaces; // sweets_layer_surface.link
	struct wlr_box usable_area;    // full box minus exclusive layer zones

	struct wl_listener frame;
	struct wl_listener request_state;
	struct wl_listener destroy;
};

// Initialize the output list and start listening for new outputs
void sweets_output_init(struct sweets_compositor *compositor);

// Apply current monitor config to all connected outputs
void sweets_output_apply_config(struct sweets_compositor *compositor);

#endif
