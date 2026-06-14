#ifndef SWEETS_SERVER_H
#define SWEETS_SERVER_H

#include <stdbool.h>
#include <time.h>
#include <wayland-server-core.h>

struct sweets_seat;
struct sweets_config;
struct sweets_ipc;

// Core compositor runtime
struct sweets_server {
	struct wl_display *wl_display;
	struct wl_event_loop *event_loop;

	struct wlr_backend *backend;
	struct wlr_renderer *renderer;
	struct wlr_allocator *allocator;

	struct wlr_compositor *compositor;
	struct wlr_subcompositor *subcompositor;
	struct wlr_data_device_manager *data_device_manager;

	struct wlr_output_layout *output_layout;
	struct wlr_scene *scene;
	struct wlr_scene_output_layout *scene_layout;

	struct wl_list outputs; // sweets_output.link
	struct wl_listener new_output;

	// Scene layering, lowest to highest:
	//   layer_trees[BACKGROUND] < layer_trees[BOTTOM] < normal_tree <
	//   layer_trees[TOP] < layer_trees[OVERLAY]
	// Indexed by enum zwlr_layer_shell_v1_layer (0..3).
	struct wlr_scene_tree *layer_trees[4];
	struct wlr_scene_tree *normal_tree; // xdg toplevels

	struct wlr_xdg_shell *xdg_shell;
	struct wl_listener new_xdg_toplevel;
	struct wl_listener new_xdg_popup;

	struct wlr_layer_shell_v1 *layer_shell;
	struct wl_listener new_layer_surface;

	struct wlr_xdg_decoration_manager_v1 *xdg_decoration_manager;
	struct wl_listener new_toplevel_decoration;

	struct sweets_seat *seat;
	struct sweets_config *config;
	struct sweets_ipc *ipc;

	// Signal sources that terminate the event loop on SIGINT/SIGTERM
	struct wl_event_source *sigint_source;
	struct wl_event_source *sigterm_source;

	const char *socket;

	// Diagnostics: process start, and a latch so the first rendered frame
	// is logged exactly once (startup "time to first frame")
	struct timespec start_time;
	bool first_frame_logged;
};

// Create the display, backend, renderer, allocator, scene, and core globals
// Returns false and leaves teardown to sweets_server_finish on failure
bool sweets_server_init(struct sweets_server *server);

// Open the Wayland socket and start the backend. Sets WAYLAND_DISPLAY
bool sweets_server_start(struct sweets_server *server);

// Run the Wayland event loop until terminated
void sweets_server_run(struct sweets_server *server);

// Tear down everything
void sweets_server_finish(struct sweets_server *server);

#endif
