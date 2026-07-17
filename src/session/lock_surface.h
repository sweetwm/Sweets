#ifndef SWEETS_SESSION_LOCK_SURFACE_H
#define SWEETS_SESSION_LOCK_SURFACE_H

#include <stdbool.h>
#include <wayland-server-core.h>

struct wlr_scene_tree;
struct wlr_session_lock_surface_v1;
struct wlr_surface;

struct sweets_lock_surface_attachment {
	struct wlr_session_lock_surface_v1 *surface;
	struct wl_listener destroy;
	struct wl_listener map;
};

typedef struct wlr_scene_tree *(*sweets_lock_surface_scene_create_func)(
	struct wlr_scene_tree *parent, struct wlr_surface *surface);

bool sweets_lock_surface_attach(struct sweets_lock_surface_attachment *state,
	struct wlr_scene_tree *parent,
	struct wlr_session_lock_surface_v1 *surface,
	wl_notify_func_t destroy_notify, wl_notify_func_t map_notify);

bool sweets_lock_surface_attach_with_create(
	struct sweets_lock_surface_attachment *state,
	struct wlr_scene_tree *parent,
	struct wlr_session_lock_surface_v1 *surface,
	wl_notify_func_t destroy_notify, wl_notify_func_t map_notify,
	sweets_lock_surface_scene_create_func create_scene);

void sweets_lock_surface_detach(struct sweets_lock_surface_attachment *state);

#endif
