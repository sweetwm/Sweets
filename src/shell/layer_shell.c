#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_layer_shell_v1.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "layout/layout.h"
#include "output/output.h"
#include "session/lock.h"
#include "shell/layer_shell.h"
#include "shell/view/view.h"
#include "shell/xdg/popup.h"
#include "workspace/workspace.h"

// A layer-shell surface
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
	struct wl_listener new_popup;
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
	// Configure exclusive-zone surfaces first
	wl_list_for_each (surface, &output->layer_surfaces, link) {
		if (surface->mapped &&
			surface->layer_surface->current.exclusive_zone > 0) {
			wlr_scene_layer_surface_v1_configure(
				surface->scene, &full, &usable);
		}
	}
	// Then place surfaces without exclusive zones
	wl_list_for_each (surface, &output->layer_surfaces, link) {
		if (surface->mapped &&
			surface->layer_surface->current.exclusive_zone <= 0) {
			wlr_scene_layer_surface_v1_configure(
				surface->scene, &full, &usable);
		}
	}
	output->usable_area = usable;
}

// Topmost mapped layer surface
static struct sweets_layer_surface *topmost_keyboard_layer(
	struct sweets_compositor *compositor) {
	struct sweets_layer_surface *best = NULL;
	enum zwlr_layer_shell_v1_layer best_layer = 0;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct sweets_layer_surface *surface;
		wl_list_for_each (surface, &output->layer_surfaces, link) {
			struct wlr_layer_surface_v1_state *state =
				&surface->layer_surface->current;
			if (!surface->mapped ||
				state->keyboard_interactive ==
					ZWLR_LAYER_SURFACE_V1_KEYBOARD_INTERACTIVITY_NONE ||
				state->layer < ZWLR_LAYER_SHELL_V1_LAYER_TOP) {
				continue;
			}
			// List head is newest; ">" keeps same-layer order
			if (best == NULL || state->layer > best_layer) {
				best = surface;
				best_layer = state->layer;
			}
		}
	}
	return best;
}

static void enter_layer_keyboard(
	struct sweets_seat *seat, struct wlr_surface *surface) {
	struct wlr_seat *wlr_seat = seat->wlr_seat;
	if (wlr_seat->keyboard_state.focused_surface != surface) {
		struct wlr_keyboard *keyboard = wlr_seat_get_keyboard(wlr_seat);
		if (keyboard != NULL) {
			wlr_seat_keyboard_notify_enter(wlr_seat, surface,
				keyboard->keycodes, keyboard->num_keycodes,
				&keyboard->modifiers);
		}
	}
	sweets_ime_set_focus(seat, surface);
}

static void repair_keyboard_focus(struct sweets_compositor *compositor) {
	if (sweets_session_lock_active(compositor)) {
		return;
	}
	struct wlr_seat *seat = compositor->seat->wlr_seat;
	struct sweets_layer_surface *layer = topmost_keyboard_layer(compositor);

	if (layer != NULL) {
		enter_layer_keyboard(
			compositor->seat, layer->layer_surface->surface);
		return;
	}

	// No keyboard layer wants focus
	struct wlr_surface *focused = seat->keyboard_state.focused_surface;
	if (focused != NULL &&
		wlr_layer_surface_v1_try_from_wlr_surface(focused) != NULL) {
		sweets_view_focus_active(compositor);
	}
}

static void rearrange(struct sweets_layer_surface *surface) {
	sweets_layer_arrange(surface->output);
	sweets_layout_arrange(surface->compositor);
	repair_keyboard_focus(surface->compositor);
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
	if (layer_surface->current.committed &
		WLR_LAYER_SURFACE_V1_STATE_LAYER) {
		wlr_scene_node_reparent(&surface->scene->tree->node,
			surface->compositor
				->layer_trees[layer_surface->current.layer]);
	}
	if (layer_surface->current.committed == 0 &&
		surface->mapped == layer_surface->surface->mapped) {
		return;
	}
	rearrange(surface);
}

static void layer_handle_new_popup(struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, new_popup);
	struct wlr_xdg_popup *xdg_popup = data;
	sweets_layer_popup_create(surface->compositor, xdg_popup,
		surface->scene->tree, surface->output->wlr_output);
}

static void layer_handle_scene_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_layer_surface *surface =
		wl_container_of(listener, surface, destroy);
	struct sweets_output *output = surface->output;
	struct sweets_compositor *compositor = surface->compositor;

	// wlroots frees the scene wrapper before this listener runs
	surface->layer_surface->surface->data = NULL;
	wl_list_remove(&surface->map.link);
	wl_list_remove(&surface->unmap.link);
	wl_list_remove(&surface->commit.link);
	wl_list_remove(&surface->new_popup.link);
	wl_list_remove(&surface->destroy.link);
	wl_list_remove(&surface->link);
	free(surface);

	sweets_layer_arrange(output);
	sweets_layout_arrange(compositor);
	repair_keyboard_focus(compositor);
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
	layer_surface->surface->data = surface->scene->tree;

	surface->map.notify = layer_handle_map;
	wl_signal_add(&layer_surface->surface->events.map, &surface->map);
	surface->unmap.notify = layer_handle_unmap;
	wl_signal_add(&layer_surface->surface->events.unmap, &surface->unmap);
	surface->commit.notify = layer_handle_commit;
	wl_signal_add(&layer_surface->surface->events.commit, &surface->commit);
	surface->new_popup.notify = layer_handle_new_popup;
	wl_signal_add(&layer_surface->events.new_popup, &surface->new_popup);
	surface->destroy.notify = layer_handle_scene_destroy;
	wl_signal_add(
		&surface->scene->tree->node.events.destroy, &surface->destroy);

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

bool sweets_layer_surface_is_overlay(struct wlr_surface *surface) {
	if (surface == NULL) {
		return false;
	}
	struct wlr_layer_surface_v1 *layer =
		wlr_layer_surface_v1_try_from_wlr_surface(
			wlr_surface_get_root_surface(surface));
	return layer != NULL &&
	       layer->current.layer == ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY;
}

void sweets_layer_focus_on_click(
	struct sweets_compositor *compositor, struct wlr_surface *surface) {
	if (surface == NULL || sweets_session_lock_active(compositor)) {
		return;
	}
	struct wlr_layer_surface_v1 *layer =
		wlr_layer_surface_v1_try_from_wlr_surface(
			wlr_surface_get_root_surface(surface));
	if (layer == NULL || !layer->surface->mapped ||
		layer->current.keyboard_interactive !=
			ZWLR_LAYER_SURFACE_V1_KEYBOARD_INTERACTIVITY_ON_DEMAND) {
		return;
	}
	enter_layer_keyboard(compositor->seat, layer->surface);
}

void sweets_layer_close_output(struct sweets_output *output) {
	struct sweets_layer_surface *surface, *tmp;
	wl_list_for_each_safe (surface, tmp, &output->layer_surfaces, link) {
		wlr_layer_surface_v1_destroy(surface->layer_surface);
	}
}
