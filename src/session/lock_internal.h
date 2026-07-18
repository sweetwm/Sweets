#ifndef SWEETS_SESSION_LOCK_INTERNAL_H
#define SWEETS_SESSION_LOCK_INTERNAL_H

#include <stdbool.h>
#include <wayland-server-core.h>

#include "session/lock_surface.h"

struct sweets_compositor;
struct sweets_output;
struct wlr_scene_rect;
struct wlr_scene_tree;
struct wlr_session_lock_manager_v1;
struct wlr_session_lock_v1;
struct wlr_surface;

struct sweets_session_lock_output {
	struct wl_list link; // sweets_session_lock.outputs
	struct sweets_session_lock *lock;
	struct sweets_output *output;
	struct wlr_scene_tree *tree;
	struct wlr_scene_rect *background;
	struct sweets_lock_surface_attachment attachment;
	bool revealed; // mapped and lifted above the freeze snapshot
};

struct sweets_session_lock {
	struct sweets_compositor *compositor;
	struct wlr_session_lock_manager_v1 *manager;
	struct wlr_session_lock_v1 *lock;
	struct wl_list outputs; // sweets_session_lock_output.link
	struct wlr_surface *focused;
	struct wlr_scene_tree *snapshot; // frozen desktop until surfaces paint
	bool locked;
	bool abandoned;

	struct wl_listener new_lock;
	struct wl_listener manager_destroy;
	struct wl_listener lock_new_surface;
	struct wl_listener lock_unlock;
	struct wl_listener lock_destroy;
};

void sweets_session_lock_destroy_snapshot(struct sweets_session_lock *lock);
void sweets_session_lock_destroy_outputs(struct sweets_session_lock *lock);
void sweets_session_lock_abandon_surfaces(struct sweets_session_lock *lock);
bool sweets_session_lock_create_outputs(struct sweets_session_lock *lock);
void sweets_session_lock_handle_new_surface(
	struct wl_listener *listener, void *data);

#endif
