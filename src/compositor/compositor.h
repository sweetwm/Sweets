#ifndef SWEETS_COMPOSITOR_H
#define SWEETS_COMPOSITOR_H

#include <stdbool.h>
#include <stdint.h>
#include <sys/types.h>
#include <time.h>
#include <wayland-server-core.h>

#include "config/error.h"

struct wlr_session;
struct sweets_seat;
struct sweets_config;
struct sweets_config_watcher;
struct sweets_idle;
struct sweets_ipc;
struct sweets_output;
struct sweets_process_supervisor;
struct sweets_config_error_nag;
struct sweets_special_workspace;
struct sweets_xwayland;
struct sweets_session_lock;
struct sweets_workspace;
struct wlr_data_control_manager_v1;
struct wlr_ext_data_control_manager_v1;
struct wlr_ext_foreign_toplevel_list_v1;
struct wlr_ext_workspace_manager_v1;
struct wlr_foreign_toplevel_manager_v1;
struct wlr_gamma_control_manager_v1;
struct wlr_input_method_manager_v2;
struct wlr_keyboard_shortcuts_inhibit_manager_v1;
struct wlr_primary_selection_v1_device_manager;
struct wlr_pointer_constraints_v1;
struct wlr_screencopy_manager_v1;
struct wlr_ext_image_copy_capture_manager_v1;
struct wlr_ext_foreign_toplevel_image_capture_source_manager_v1;
struct wlr_output_power_manager_v1;
struct wlr_output_manager_v1;
struct wlr_relative_pointer_manager_v1;
struct wlr_security_context_manager_v1;
struct wlr_scene_tree;
struct wlr_scene_rect;
struct wlr_tearing_control_manager_v1;
struct wlr_text_input_manager_v3;
struct wlr_tablet_manager_v2;
struct wlr_virtual_keyboard_manager_v1;
struct wlr_virtual_pointer_manager_v1;
struct wlr_xdg_activation_v1;
struct wlr_xdg_toplevel_icon_manager_v1;
struct wlr_xdg_foreign_registry;
struct wlr_xdg_foreign_v1;
struct wlr_xdg_foreign_v2;

// Core compositor runtime
struct sweets_compositor {
	struct wl_display *wl_display;
	struct wl_event_loop *event_loop;

	struct wlr_backend *backend;
	struct wlr_session *session; // NULL on nested/headless backends
	struct wlr_renderer *renderer;
	struct wlr_allocator *allocator;

	struct wlr_compositor *wlr_compositor;
	struct wlr_subcompositor *subcompositor;
	struct wlr_data_device_manager *data_device_manager;
	struct wlr_data_control_manager_v1 *data_control_manager;
	struct wlr_ext_data_control_manager_v1 *ext_data_control_manager;
	struct wlr_primary_selection_v1_device_manager
		*primary_selection_manager;
	struct wlr_relative_pointer_manager_v1 *relative_pointer_manager;
	struct wlr_pointer_constraints_v1 *pointer_constraints;
	struct wl_listener pointer_constraints_new_constraint;
	struct wl_listener pointer_constraints_destroy;
	struct wlr_text_input_manager_v3 *text_input_manager;
	struct wlr_input_method_manager_v2 *input_method_manager;
	struct wlr_virtual_keyboard_manager_v1 *virtual_keyboard_manager;
	struct wl_listener virtual_keyboard_new;
	struct wl_listener virtual_keyboard_destroy;
	struct wlr_virtual_pointer_manager_v1 *virtual_pointer_manager;
	struct wl_listener virtual_pointer_new;
	struct wl_listener virtual_pointer_destroy;
	struct wlr_tablet_manager_v2 *tablet_manager;
	struct wlr_tearing_control_manager_v1 *tearing_manager;
	struct wlr_content_type_manager_v1 *content_type_manager;

	struct wlr_output_layout *output_layout;
	struct wlr_scene *scene;
	struct wlr_scene_output_layout *scene_layout;
	struct wlr_gamma_control_manager_v1 *gamma_control_manager;

	struct wl_list outputs; // sweets_output.link
	struct sweets_output *active_output;
	struct sweets_special_workspace *special_workspace;
	struct wl_list close_snapshots;
	struct wl_listener new_output;

	// Atomic layout transaction (see transaction_engine.c). Covers discrete
	// relayouts and continuous pointer resize (queued rounds)
	struct wl_list txn_views; // sweets_view.txn.link
	struct wl_event_source *txn_timer;
	bool txn_active; // a round is in flight, waiting for client buffers

	// Scene trees low to high: background, bottom, normal, float, top,
	// special, overlay, layer-popup, fullscreen. layer_trees[] is indexed
	// by zwlr_layer_shell_v1_layer (0..3)
	struct wlr_scene_tree *layer_trees[4];
	struct wlr_scene_tree *normal_tree; // tiled xdg toplevels
	struct wlr_scene_tree *float_tree;  // floating toplevels, above tiled
	// layer-shell popups, above every layer so a bottom/background panel's
	// menu is never occluded; below fullscreen
	struct wlr_scene_tree *layer_popup_tree;
	struct wlr_scene_tree *fullscreen_tree; // covers all layers, topmost
	// Override-redirect X11 surfaces (menus, tooltips); above fullscreen,
	// below the session lock
	struct wlr_scene_tree *unmanaged_tree;
	struct wlr_scene_tree *session_lock_tree; // topmost lock covers

	// Solid-color fill below everything for the empty desktop
	struct wlr_scene_rect *background_rect;

	struct wlr_xdg_shell *xdg_shell;
	struct wl_listener new_xdg_toplevel;
	struct wlr_xdg_activation_v1 *xdg_activation;
	struct wl_listener xdg_activation_request;
	struct wl_listener xdg_activation_destroy;
	struct wlr_xdg_toplevel_icon_manager_v1 *xdg_toplevel_icon_manager;
	struct wl_listener xdg_toplevel_icon_set;
	struct wl_listener xdg_toplevel_icon_destroy;
	struct wlr_xdg_foreign_registry *xdg_foreign_registry;
	struct wlr_xdg_foreign_v1 *xdg_foreign_v1;
	struct wlr_xdg_foreign_v2 *xdg_foreign_v2;

	struct wlr_layer_shell_v1 *layer_shell;
	struct wl_listener new_layer_surface;

	struct wlr_xdg_decoration_manager_v1 *xdg_decoration_manager;
	struct wl_listener new_toplevel_decoration;

	// NULL unless built with XWayland and the server was created
	struct sweets_xwayland *xwayland;
	// Override-redirect X11 surfaces (sweets_xwayland_unmanaged.link)
	struct wl_list unmanaged_surfaces;

	struct wlr_foreign_toplevel_manager_v1 *foreign_toplevel_manager;
	struct wlr_ext_foreign_toplevel_list_v1 *ext_foreign_toplevel_list;
	struct wlr_ext_workspace_manager_v1 *ext_workspace_manager;
	struct wl_listener ext_workspace_commit;
	struct wlr_keyboard_shortcuts_inhibit_manager_v1
		*shortcuts_inhibit_manager;
	struct wl_listener shortcuts_inhibit_new_inhibitor;
	struct wl_listener shortcuts_inhibit_destroy;

	// Screen-capture globals
	struct wlr_screencopy_manager_v1 *screencopy_manager;
	struct wlr_ext_image_copy_capture_manager_v1
		*ext_image_copy_capture_manager;
	// Per-window capture (window-only screen sharing)
	struct wlr_ext_foreign_toplevel_image_capture_source_manager_v1
		*foreign_toplevel_capture_manager;
	struct wl_listener foreign_toplevel_capture_request;
	struct wl_listener foreign_toplevel_capture_manager_destroy;

	// Sandbox identity for sandboxed clients; pairs with a global filter
	struct wlr_security_context_manager_v1 *security_context_manager;

	struct wlr_output_power_manager_v1 *output_power_manager;
	struct wlr_output_manager_v1 *output_manager;
	struct wl_listener output_manager_apply;
	struct wl_listener output_manager_test;
	struct wl_listener output_power_set_mode;
	struct wl_listener output_power_destroy;

	struct sweets_seat *seat;
	struct sweets_config *config;
	struct sweets_config_watcher *config_watcher;
	struct sweets_config_error config_error; // last load/reload failure
	struct sweets_config_error_nag *config_error_nag;
	struct sweets_process_supervisor *processes;
	struct sweets_ipc *ipc;
	struct sweets_idle *idle;
	struct sweets_session_lock *session_lock;

	// Signal sources that terminate the event loop on SIGINT/SIGTERM
	struct wl_event_source *sigint_source;
	struct wl_event_source *sigterm_source;

	// Set during teardown so output destroy skips pointless hotplug policy
	bool shutting_down;

	const char *socket;

	// Process start, plus a latch to log time-to-first-frame once
	struct timespec start_time;
	bool first_frame_logged;

	// Monotonic focus clock; stamped onto views for MRU directional focus
	uint32_t focus_clock;
};

// Create core Wayland and wlroots objects
// Returns false on setup failure
bool sweets_compositor_init(struct sweets_compositor *compositor);

// Open the Wayland socket and start the backend
bool sweets_compositor_start(struct sweets_compositor *compositor);

// Run the Wayland event loop until terminated
void sweets_compositor_run(struct sweets_compositor *compositor);

// Tear down everything
void sweets_compositor_finish(struct sweets_compositor *compositor);

#endif
