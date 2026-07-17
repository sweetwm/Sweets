#include "session/lock_surface.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_session_lock_v1.h>

bool sweets_lock_surface_attach_with_create(
	struct sweets_lock_surface_attachment *state,
	struct wlr_scene_tree *parent,
	struct wlr_session_lock_surface_v1 *surface,
	wl_notify_func_t destroy_notify, wl_notify_func_t map_notify,
	sweets_lock_surface_scene_create_func create_scene) {
	if (state == NULL || parent == NULL || surface == NULL ||
		surface->surface == NULL || destroy_notify == NULL ||
		map_notify == NULL || create_scene == NULL ||
		state->surface != NULL) {
		return false;
	}

	if (create_scene(parent, surface->surface) == NULL) {
		return false;
	}

	state->destroy.notify = destroy_notify;
	wl_signal_add(&surface->events.destroy, &state->destroy);
	state->map.notify = map_notify;
	wl_signal_add(&surface->surface->events.map, &state->map);

	// Surface publication proves both listeners are linked
	state->surface = surface;
	return true;
}

bool sweets_lock_surface_attach(struct sweets_lock_surface_attachment *state,
	struct wlr_scene_tree *parent,
	struct wlr_session_lock_surface_v1 *surface,
	wl_notify_func_t destroy_notify, wl_notify_func_t map_notify) {
	return sweets_lock_surface_attach_with_create(state, parent, surface,
		destroy_notify, map_notify, wlr_scene_subsurface_tree_create);
}

void sweets_lock_surface_detach(struct sweets_lock_surface_attachment *state) {
	if (state == NULL || state->surface == NULL) {
		return;
	}
	wl_list_remove(&state->destroy.link);
	wl_list_remove(&state->map.link);
	state->surface = NULL;
}
