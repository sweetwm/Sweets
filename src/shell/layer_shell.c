#include <stdlib.h>
#include <wlr/types/wlr_layer_shell_v1.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "compositor.h"
#include "layout/layout.h"
#include "output.h"
#include "shell/layer_shell.h"
#include "workspace/workspace.h"

// A layer-shell surface (panel, wallpaper, notification, launcher, ...)
struct sweets_layer_surface {
	struct wl_list link; // sweets_output.layer_surfaces
	struct sweets_compositor *compositor;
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
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output->wlr_output == wlr_output) {
			return output;
		}
	}
	return NULL;
}

void sweets_layer_arrange(struct sweets_output *output) {
	struct wlr_box full;
	wlr_output_layout_get_box(
		output->compositor->output_layout, output->wlr_output, &full);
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
	sweets_layout_arrange(surface->compositor);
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
		// First configure so the client can size and map itself
		struct wlr_box full;
		wlr_output_layout_get_box(surface->compositor->output_layout,
			surface->output->wlr_output, &full);
		struct wlr_box usable = surface->output->usable_area;
		wlr_scene_layer_surface_v1_configure(
			surface->scene, &full, &usable);
		return;
	}
	// Anchor or exclusive zone may have changed
	rearrange(surface);
}

static void layer_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, destroy);
	struct sweets_output *output = surface->output;
	struct sweets_compositor *compositor = surface->compositor;

	wl_list_remove(&surface->map.link);
	wl_list_remove(&surface->unmap.link);
	wl_list_remove(&surface->commit.link);
	wl_list_remove(&surface->destroy.link);
	wl_list_remove(&surface->link);
	free(surface);

	sweets_layer_arrange(output);
	sweets_layout_arrange(compositor);
}

static void handle_new_layer_surface(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, new_layer_surface);
	struct wlr_layer_surface_v1 *layer_surface = data;
	wlr_log(WLR_INFO, "new layer surface: namespace=%s layer=%d",
		layer_surface->namespace, layer_surface->pending.layer);

	// Clients may leave the output unset; place it on the current output
	if (layer_surface->output == NULL) {
		struct sweets_output *output =
			sweets_output_current(compositor);
		if (output == NULL) {
			wlr_log(WLR_ERROR,
				"no output for layer surface; closing");
			wlr_layer_surface_v1_destroy(layer_surface);
			return;
		}
		layer_surface->output = output->wlr_output;
	}
	struct sweets_output *output =
		output_from_wlr(compositor, layer_surface->output);
	if (output == NULL) {
		wlr_layer_surface_v1_destroy(layer_surface);
		return;
	}

	struct sweets_layer_surface *surface = calloc(1, sizeof(*surface));
	if (surface == NULL) {
		wlr_layer_surface_v1_destroy(layer_surface);
		return;
	}
	surface->compositor = compositor;
	surface->output = output;
	surface->layer_surface = layer_surface;
	surface->scene = wlr_scene_layer_surface_v1_create(
		compositor->layer_trees[layer_surface->pending.layer],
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

bool sweets_layer_shell_init(struct sweets_compositor *compositor) {
	compositor->layer_shell =
		wlr_layer_shell_v1_create(compositor->wl_display, 4);
	if (compositor->layer_shell == NULL) {
		wlr_log(WLR_ERROR, "failed to create layer shell");
		return false;
	}
	compositor->new_layer_surface.notify = handle_new_layer_surface;
	wl_signal_add(&compositor->layer_shell->events.new_surface,
		&compositor->new_layer_surface);
	return true;
}

void sweets_layer_shell_finish(struct sweets_compositor *compositor) {
	if (compositor->layer_shell == NULL) {
		return;
	}
	wl_list_remove(&compositor->new_layer_surface.link);
}

void sweets_layer_close_output(struct sweets_output *output) {
	struct sweets_layer_surface *surface, *tmp;
	wl_list_for_each_safe (surface, tmp, &output->layer_surfaces, link) {
		// Fires the destroy handler, which unlinks and frees it
		wlr_layer_surface_v1_destroy(surface->layer_surface);
	}
}
