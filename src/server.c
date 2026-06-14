#include "sweets/server.h"

#include <signal.h>
#include <stdlib.h>
#include <wlr/backend.h>
#include <wlr/render/allocator.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/types/wlr_xdg_output_v1.h>
#include <wlr/util/log.h>

#include "sweets/config.h"
#include "sweets/decoration.h"
#include "sweets/input.h"
#include "sweets/ipc.h"
#include "sweets/layer_shell.h"
#include "sweets/output.h"
#include "sweets/shell.h"
#include "sweets/timing.h"

// wl_compositor global version advertised to clients
#define SWEETS_COMPOSITOR_VERSION 6

static int handle_terminate(int signal, void *data) {
	struct wl_display *wl_display = data;
	wlr_log(WLR_INFO, "caught signal %d, terminating", signal);
	wl_display_terminate(wl_display);
	return 0;
}

bool sweets_server_init(struct sweets_server *server) {
	server->wl_display = wl_display_create();
	if (!server->wl_display) {
		wlr_log(WLR_ERROR, "failed to create wl_display");
		return false;
	}
	server->event_loop = wl_display_get_event_loop(server->wl_display);

	// Config has no wlroots dependency; load it up front so input and
	// layout can rely on it. A missing or broken file falls back to
	// defaults
	server->config = sweets_config_load(NULL);
	if (server->config == NULL) {
		server->config = sweets_config_default();
	}
	if (server->config == NULL) {
		wlr_log(WLR_ERROR, "failed to build config");
		return false;
	}

	// NULL session
	server->backend = wlr_backend_autocreate(server->event_loop, NULL);
	if (!server->backend) {
		wlr_log(WLR_ERROR, "failed to create backend");
		return false;
	}

	// Register for outputs
	sweets_output_init(server);

	server->renderer = wlr_renderer_autocreate(server->backend);
	if (!server->renderer) {
		wlr_log(WLR_ERROR, "failed to create renderer");
		return false;
	}
	if (!wlr_renderer_init_wl_display(
		    server->renderer, server->wl_display)) {
		wlr_log(WLR_ERROR, "failed to init renderer on wl_display");
		return false;
	}

	server->allocator =
		wlr_allocator_autocreate(server->backend, server->renderer);
	if (!server->allocator) {
		wlr_log(WLR_ERROR, "failed to create allocator");
		return false;
	}

	// Core globals
	server->compositor = wlr_compositor_create(server->wl_display,
		SWEETS_COMPOSITOR_VERSION, server->renderer);
	server->subcompositor = wlr_subcompositor_create(server->wl_display);
	server->data_device_manager =
		wlr_data_device_manager_create(server->wl_display);

	server->output_layout = wlr_output_layout_create(server->wl_display);
	// xdg-output lets panels/bars (waybar, etc.) enumerate output geometry
	wlr_xdg_output_manager_v1_create(
		server->wl_display, server->output_layout);

	server->scene = wlr_scene_create();
	server->scene_layout = wlr_scene_attach_output_layout(
		server->scene, server->output_layout);

	// Scene trees in z-order: background, bottom, normal windows, top,
	// overlay. Creation order is stacking order (later is higher). Indices
	// match enum zwlr_layer_shell_v1_layer (0=background..3=overlay)
	server->layer_trees[0] = wlr_scene_tree_create(&server->scene->tree);
	server->layer_trees[1] = wlr_scene_tree_create(&server->scene->tree);
	server->normal_tree = wlr_scene_tree_create(&server->scene->tree);
	server->layer_trees[2] = wlr_scene_tree_create(&server->scene->tree);
	server->layer_trees[3] = wlr_scene_tree_create(&server->scene->tree);

	server->seat = sweets_seat_create(server);
	if (server->seat == NULL) {
		return false;
	}

	if (!sweets_xdg_shell_init(server)) {
		return false;
	}
	if (!sweets_layer_shell_init(server)) {
		return false;
	}
	if (!sweets_decoration_init(server)) {
		return false;
	}

	server->sigint_source = wl_event_loop_add_signal(server->event_loop,
		SIGINT, handle_terminate, server->wl_display);
	server->sigterm_source = wl_event_loop_add_signal(server->event_loop,
		SIGTERM, handle_terminate, server->wl_display);

	wlr_log(WLR_INFO, "server initialized in %.1f ms",
		sweets_timer_elapsed_ms(&server->start_time));
	return true;
}

bool sweets_server_start(struct sweets_server *server) {
	server->socket = wl_display_add_socket_auto(server->wl_display);
	if (!server->socket) {
		wlr_log(WLR_ERROR, "failed to open wayland socket");
		return false;
	}

	if (!wlr_backend_start(server->backend)) {
		wlr_log(WLR_ERROR, "failed to start backend");
		return false;
	}

	setenv("WAYLAND_DISPLAY", server->socket, true);
	wlr_log(WLR_INFO, "ready on WAYLAND_DISPLAY=%s in %.1f ms",
		server->socket, sweets_timer_elapsed_ms(&server->start_time));

	// IPC is optional: a failure here must not stop the compositor
	server->ipc = sweets_ipc_create(server);
	return true;
}

void sweets_server_run(struct sweets_server *server) {
	wl_display_run(server->wl_display);
}

void sweets_server_finish(struct sweets_server *server) {
	if (!server->wl_display) {
		return;
	}

	wl_display_destroy_clients(server->wl_display);

	sweets_ipc_destroy(server->ipc);

	// Clients are gone, so no new toplevels/popups/layer surfaces arrive
	sweets_xdg_shell_finish(server);
	sweets_layer_shell_finish(server);
	sweets_decoration_finish(server);

	// Tear down input before the backend so device-destroy listeners
	sweets_seat_destroy(server->seat);

	if (server->sigint_source) {
		wl_event_source_remove(server->sigint_source);
	}
	if (server->sigterm_source) {
		wl_event_source_remove(server->sigterm_source);
	}
	if (server->scene) {
		wlr_scene_node_destroy(&server->scene->tree.node);
	}
	if (server->allocator) {
		wlr_allocator_destroy(server->allocator);
	}
	if (server->renderer) {
		wlr_renderer_destroy(server->renderer);
	}
	if (server->backend) {
		// Stop listening before destroy fans out per-output destroy
		// events
		wl_list_remove(&server->new_output.link);
		wlr_backend_destroy(server->backend);
	}

	// Frees the remaining display-owned globals
	wl_display_destroy(server->wl_display);

	sweets_config_destroy(server->config);
}
