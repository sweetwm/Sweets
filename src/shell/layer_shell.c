#include <stdlib.h>
#include <wlr/types/wlr_layer_shell_v1.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "sweets/layer_shell.h"
#include "sweets/layout.h"
#include "sweets/output.h"
#include "sweets/server.h"
#include "sweets/workspace.h"

// A layer-shell surface (panel, wallpaper, notification, launcher, ...)
struct sweets_layer_surface {
	struct wl_list link; // sweets_output.layer_surfaces
	struct sweets_server *server;
	struct sweets_output *output;
	struct wlr_layer_surface_v1 *layer_surface;
	struct wlr_scene_layer_surface_v1 *scene;
	bool mapped;

	struct wl_listener map;
	struct wl_listener unmap;
	struct wl_listener commit;
	struct wl_listener destroy;
};

static struct sweets_output *output_from_wlr(
	struct sweets_server *server, struct wlr_output *wlr_output) {
	struct sweets_output *output;
	wl_list_for_each (output, &server->outputs, link) {
		if (output->wlr_output == wlr_output) {
			return output;
		}
	}
	return NULL;
}

void sweets_layer_arrange(struct sweets_output *output) {
	struct wlr_box full;
	wlr_output_layout_get_box(
		output->server->output_layout, output->wlr_output, &full);
	struct wlr_box usable = full;

	struct sweets_layer_surface *surface;
	// Exclusive-zone surfaces (bars) reserve their edge first...
	wl_list_for_each (surface, &output->layer_surfaces, link) {
		if (surface->mapped &&
			surface->layer_surface->current.exclusive_zone > 0) {
			wlr_scene_layer_surface_v1_configure(
				surface->scene, &full, &usable);
		}
	}
	// ...then the rest are positioned within whatever space remains
	wl_list_for_each (surface, &output->layer_surfaces, link) {
		if (surface->mapped &&
			surface->layer_surface->current.exclusive_zone <= 0) {
			wlr_scene_layer_surface_v1_configure(
				surface->scene, &full, &usable);
		}
	}
	output->usable_area = usable;
}

static void rearrange(struct sweets_layer_surface *surface) {
	sweets_layer_arrange(surface->output);
	sweets_layout_arrange(surface->server);
}

static void layer_handle_map(struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, map);
	surface->mapped = true;
	rearrange(surface);
}

static void layer_handle_unmap(struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, unmap);
	surface->mapped = false;
	rearrange(surface);
}

static void layer_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, commit);
	struct wlr_layer_surface_v1 *layer_surface = surface->layer_surface;

	if (layer_surface->initial_commit) {
		// Send the first configure so the client can size and map
		// itself
		struct wlr_box full;
		wlr_output_layout_get_box(surface->server->output_layout,
			surface->output->wlr_output, &full);
		struct wlr_box usable = surface->output->usable_area;
		wlr_scene_layer_surface_v1_configure(
			surface->scene, &full, &usable);
		return;
	}
	// Anchor / !!! exclusive zone may have changed on a later commit !!!
	rearrange(surface);
}

static void layer_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, destroy);
	struct sweets_output *output = surface->output;
	struct sweets_server *server = surface->server;

	wl_list_remove(&surface->map.link);
	wl_list_remove(&surface->unmap.link);
	wl_list_remove(&surface->commit.link);
	wl_list_remove(&surface->destroy.link);
	wl_list_remove(&surface->link);
	free(surface);

	sweets_layer_arrange(output);
	sweets_layout_arrange(server);
}

static void handle_new_layer_surface(struct wl_listener *listener, void *data) {
	struct sweets_server *server =
		wl_container_of(listener, server, new_layer_surface);
	struct wlr_layer_surface_v1 *layer_surface = data;
	wlr_log(WLR_INFO, "new layer surface: namespace=%s layer=%d",
		layer_surface->namespace, layer_surface->pending.layer);

	// Clients may leave the output unset; place it on the current output
	if (layer_surface->output == NULL) {
		struct sweets_output *output = sweets_output_current(server);
		if (output == NULL) {
			wlr_log(WLR_ERROR,
				"no output for layer surface; closing");
			wlr_layer_surface_v1_destroy(layer_surface);
			return;
		}
		layer_surface->output = output->wlr_output;
	}
	struct sweets_output *output =
		output_from_wlr(server, layer_surface->output);
	if (output == NULL) {
		wlr_layer_surface_v1_destroy(layer_surface);
		return;
	}

	struct sweets_layer_surface *surface = calloc(1, sizeof(*surface));
	if (surface == NULL) {
		wlr_layer_surface_v1_destroy(layer_surface);
		return;
	}
	surface->server = server;
	surface->output = output;
	surface->layer_surface = layer_surface;
	surface->scene = wlr_scene_layer_surface_v1_create(
		server->layer_trees[layer_surface->pending.layer],
		layer_surface);
	if (surface->scene == NULL) {
		free(surface);
		wlr_layer_surface_v1_destroy(layer_surface);
		return;
	}

	surface->map.notify = layer_handle_map;
	wl_signal_add(&layer_surface->surface->events.map, &surface->map);
	surface->unmap.notify = layer_handle_unmap;
	wl_signal_add(&layer_surface->surface->events.unmap, &surface->unmap);
	surface->commit.notify = layer_handle_commit;
	wl_signal_add(&layer_surface->surface->events.commit, &surface->commit);
	surface->destroy.notify = layer_handle_destroy;
	wl_signal_add(&layer_surface->events.destroy, &surface->destroy);

	wl_list_insert(&output->layer_surfaces, &surface->link);
}

bool sweets_layer_shell_init(struct sweets_server *server) {
	server->layer_shell = wlr_layer_shell_v1_create(server->wl_display, 4);
	if (server->layer_shell == NULL) {
		wlr_log(WLR_ERROR, "failed to create layer shell");
		return false;
	}
	server->new_layer_surface.notify = handle_new_layer_surface;
	wl_signal_add(&server->layer_shell->events.new_surface,
		&server->new_layer_surface);
	return true;
}

void sweets_layer_shell_finish(struct sweets_server *server) {
	if (server->layer_shell == NULL) {
		return;
	}
	wl_list_remove(&server->new_layer_surface.link);
}

void sweets_layer_close_output(struct sweets_output *output) {
	struct sweets_layer_surface *surface, *tmp;
	wl_list_for_each_safe (surface, tmp, &output->layer_surfaces, link) {
		// Fires the destroy handler, which unlinks and frees the
		// surface
		wlr_layer_surface_v1_destroy(surface->layer_surface);
	}
}
