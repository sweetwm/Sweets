#include "session/lock.h"

#include <stdlib.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_session_lock_v1.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct sweets_session_lock_output {
	struct wl_list link; // sweets_session_lock.outputs
	struct sweets_session_lock *lock;
	struct sweets_output *output;
	struct wlr_scene_tree *tree;
	struct wlr_scene_rect *background;
	struct wlr_session_lock_surface_v1 *surface;
	bool revealed; // lock surface mapped and lifted above the freeze
		       // snapshot

	struct wl_listener surface_destroy;
	struct wl_listener surface_map;
};

struct sweets_session_lock {
	struct sweets_compositor *compositor;
	struct wlr_session_lock_manager_v1 *manager;
	struct wlr_session_lock_v1 *lock;
	struct wl_list outputs; // sweets_session_lock_output.link
	struct wlr_surface *focused;
	// Frozen last desktop frame shown until each lock surface paints
	struct wlr_scene_tree *snapshot;
	bool locked;
	bool abandoned;

	struct wl_listener new_lock;
	struct wl_listener manager_destroy;
	struct wl_listener lock_new_surface;
	struct wl_listener lock_unlock;
	struct wl_listener lock_destroy;
};

static struct sweets_session_lock_output *lock_output_for_output(
	struct sweets_session_lock *lock, struct sweets_output *output) {
	struct sweets_session_lock_output *lock_output;
	wl_list_for_each (lock_output, &lock->outputs, link) {
		if (lock_output->output == output) {
			return lock_output;
		}
	}
	return NULL;
}

static void destroy_snapshot(struct sweets_session_lock *lock) {
	if (lock->snapshot == NULL) {
		return;
	}
	wlr_scene_node_destroy(&lock->snapshot->node);
	lock->snapshot = NULL;
}

static bool all_outputs_revealed(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output;
	wl_list_for_each (lock_output, &lock->outputs, link) {
		if (!lock_output->revealed) {
			return false;
		}
	}
	return true;
}

static void reveal_lock_output(struct sweets_session_lock_output *lock_output) {
	struct sweets_session_lock *lock = lock_output->lock;
	lock_output->revealed = true;
	if (lock->snapshot == NULL) {
		return;
	}
	wlr_scene_node_place_above(
		&lock_output->tree->node, &lock->snapshot->node);
	if (all_outputs_revealed(lock)) {
		destroy_snapshot(lock);
	}
}

static void focus_surface(
	struct sweets_session_lock *lock, struct wlr_surface *surface) {
	lock->focused = surface;
	struct wlr_seat *seat = lock->compositor->seat->wlr_seat;
	sweets_ime_set_focus(lock->compositor->seat, NULL);
	if (surface == NULL) {
		wlr_seat_keyboard_notify_clear_focus(seat);
		return;
	}
	struct wlr_keyboard *keyboard = wlr_seat_get_keyboard(seat);
	if (keyboard != NULL) {
		wlr_seat_keyboard_notify_enter(seat, surface,
			keyboard->keycodes, keyboard->num_keycodes,
			&keyboard->modifiers);
	}
}

static void focus_first_mapped(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output;
	wl_list_for_each (lock_output, &lock->outputs, link) {
		if (lock_output->surface != NULL &&
			lock_output->surface->surface->mapped) {
			focus_surface(lock, lock_output->surface->surface);
			return;
		}
	}
	focus_surface(lock, NULL);
}

static void refocus_if_needed(struct sweets_session_lock_output *lock_output,
	struct wlr_surface *old_surface) {
	if (old_surface == NULL || lock_output->lock->focused != old_surface) {
		return;
	}
	focus_first_mapped(lock_output->lock);
}

static void lock_output_reconfigure(
	struct sweets_session_lock_output *lock_output) {
	struct wlr_box box;
	wlr_output_layout_get_box(lock_output->lock->compositor->output_layout,
		lock_output->output->wlr_output, &box);
	if (box.width < 0) {
		box.width = 0;
	}
	if (box.height < 0) {
		box.height = 0;
	}
	wlr_scene_node_set_position(&lock_output->tree->node, box.x, box.y);
	wlr_scene_rect_set_size(lock_output->background, box.width, box.height);
	if (lock_output->surface != NULL) {
		wlr_session_lock_surface_v1_configure(
			lock_output->surface, box.width, box.height);
	}
}

static void lock_output_destroy(
	struct sweets_session_lock_output *lock_output) {
	struct wlr_surface *old_surface = NULL;
	if (lock_output->surface != NULL) {
		old_surface = lock_output->surface->surface;
		wl_list_remove(&lock_output->surface_destroy.link);
		wl_list_remove(&lock_output->surface_map.link);
		lock_output->surface = NULL;
		refocus_if_needed(lock_output, old_surface);
	}
	wl_list_remove(&lock_output->link);
	wlr_scene_node_destroy(&lock_output->tree->node);
	free(lock_output);
}

static void destroy_lock_outputs(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output, *tmp;
	wl_list_for_each_safe (lock_output, tmp, &lock->outputs, link) {
		lock_output_destroy(lock_output);
	}
}

static void remove_lock_listeners(struct sweets_session_lock *lock) {
	if (lock->lock == NULL) {
		return;
	}
	wl_list_remove(&lock->lock_new_surface.link);
	wl_list_remove(&lock->lock_unlock.link);
	wl_list_remove(&lock->lock_destroy.link);
	lock->lock = NULL;
}

static void abandon_surfaces(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output;
	wl_list_for_each (lock_output, &lock->outputs, link) {
		if (lock_output->surface == NULL) {
			continue;
		}
		wl_list_remove(&lock_output->surface_destroy.link);
		wl_list_remove(&lock_output->surface_map.link);
		lock_output->surface = NULL;
	}
	focus_surface(lock, NULL);
}

static void lock_surface_handle_map(struct wl_listener *listener, void *data) {
	struct sweets_session_lock_output *lock_output =
		wl_container_of(listener, lock_output, surface_map);
	reveal_lock_output(lock_output);
	if (lock_output->lock->focused == NULL) {
		focus_surface(lock_output->lock, lock_output->surface->surface);
	}
}

static void lock_surface_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_session_lock_output *lock_output =
		wl_container_of(listener, lock_output, surface_destroy);
	struct wlr_surface *old_surface = lock_output->surface->surface;
	wl_list_remove(&lock_output->surface_destroy.link);
	wl_list_remove(&lock_output->surface_map.link);
	lock_output->surface = NULL;
	refocus_if_needed(lock_output, old_surface);
}

static void lock_handle_new_surface(struct wl_listener *listener, void *data) {
	struct sweets_session_lock *lock =
		wl_container_of(listener, lock, lock_new_surface);
	struct wlr_session_lock_surface_v1 *surface = data;
	struct sweets_output *output =
		sweets_output_from_wlr(lock->compositor, surface->output);
	if (output == NULL) {
		wlr_log(WLR_ERROR,
			"lock surface requested for unmanaged output");
		return;
	}
	struct sweets_session_lock_output *lock_output =
		lock_output_for_output(lock, output);
	if (lock_output == NULL || lock_output->surface != NULL) {
		wlr_log(WLR_ERROR, "invalid session lock surface");
		return;
	}

	lock_output->surface = surface;
	if (wlr_scene_subsurface_tree_create(
		    lock_output->tree, surface->surface) == NULL) {
		wlr_log(WLR_ERROR, "failed to create lock surface scene");
		wl_display_terminate(lock->compositor->wl_display);
		return;
	}

	lock_output->surface_destroy.notify = lock_surface_handle_destroy;
	wl_signal_add(&surface->events.destroy, &lock_output->surface_destroy);
	lock_output->surface_map.notify = lock_surface_handle_map;
	wl_signal_add(&surface->surface->events.map, &lock_output->surface_map);
	lock_output_reconfigure(lock_output);
}

// Restore focus to the window that held it before locking (workspace MRU)
static void refocus_after_unlock(struct sweets_compositor *compositor) {
	struct sweets_output *output = sweets_output_current(compositor);
	if (output != NULL) {
		struct sweets_workspace *ws =
			&output->workspaces[output->active_workspace];
		struct sweets_view *mru = sweets_view_workspace_mru(ws, NULL);
		if (mru != NULL) {
			sweets_view_focus(mru);
			return;
		}
	}
	sweets_view_focus_active(compositor);
}

static void lock_handle_unlock(struct wl_listener *listener, void *data) {
	struct sweets_session_lock *lock =
		wl_container_of(listener, lock, lock_unlock);
	remove_lock_listeners(lock);
	destroy_lock_outputs(lock);
	destroy_snapshot(lock);
	lock->locked = false;
	lock->abandoned = false;
	lock->focused = NULL;
	wlr_scene_node_set_enabled(
		&lock->compositor->session_lock_tree->node, false);
	refocus_after_unlock(lock->compositor);
}

static void lock_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_session_lock *lock =
		wl_container_of(listener, lock, lock_destroy);
	remove_lock_listeners(lock);
	abandon_surfaces(lock);
	// Drop the frozen desktop so orphaned outputs fall back to black covers
	destroy_snapshot(lock);
	lock->abandoned = true;
	wlr_log(WLR_ERROR,
		"session lock client disappeared; keeping session locked");
}

static bool create_lock_output(
	struct sweets_session_lock *lock, struct sweets_output *output) {
	if (lock_output_for_output(lock, output) != NULL) {
		return true;
	}

	struct sweets_session_lock_output *lock_output =
		calloc(1, sizeof(*lock_output));
	if (lock_output == NULL) {
		return false;
	}
	lock_output->lock = lock;
	lock_output->output = output;
	lock_output->tree =
		wlr_scene_tree_create(lock->compositor->session_lock_tree);
	if (lock_output->tree == NULL) {
		free(lock_output);
		return false;
	}
	float black[4] = {0.0f, 0.0f, 0.0f, 1.0f};
	lock_output->background =
		wlr_scene_rect_create(lock_output->tree, 1, 1, black);
	if (lock_output->background == NULL) {
		wlr_scene_node_destroy(&lock_output->tree->node);
		free(lock_output);
		return false;
	}
	wl_list_insert(&lock->outputs, &lock_output->link);
	lock_output_reconfigure(lock_output);
	return true;
}

static bool create_outputs_for_lock(struct sweets_session_lock *lock) {
	struct sweets_output *output;
	wl_list_for_each (output, &lock->compositor->outputs, link) {
		if (!create_lock_output(lock, output)) {
			return false;
		}
	}
	return true;
}

static void deactivate_focused_view(struct sweets_compositor *compositor) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view != NULL) {
		sweets_view_set_activated(view, false);
		// Drop the focused border now; on unlock keyboard focus is gone
		// so sweets_view_focus has no prev view left to unhighlight
		if (view->revealed) {
			sweets_border_set_focused(view, false);
		}
		sweets_foreign_toplevel_update_state(view);
	}
	wlr_seat_keyboard_notify_clear_focus(compositor->seat->wlr_seat);
	sweets_ime_set_focus(compositor->seat, NULL);
}

static void manager_handle_new_lock(struct wl_listener *listener, void *data) {
	struct sweets_session_lock *lock =
		wl_container_of(listener, lock, new_lock);
	struct wlr_session_lock_v1 *wlr_lock = data;

	if (lock->locked && !lock->abandoned) {
		wlr_log(WLR_ERROR, "session is already locked");
		wlr_session_lock_v1_destroy(wlr_lock);
		return;
	}
	if (lock->abandoned) {
		destroy_lock_outputs(lock);
		destroy_snapshot(lock);
		lock->locked = false;
		lock->abandoned = false;
	}

	lock->snapshot =
		sweets_scene_snapshot(&lock->compositor->scene->tree.node,
			lock->compositor->session_lock_tree);
	deactivate_focused_view(lock->compositor);
	if (!create_outputs_for_lock(lock)) {
		wlr_log(WLR_ERROR, "failed to allocate session lock outputs");
		wl_display_terminate(lock->compositor->wl_display);
		return;
	}
	if (lock->snapshot != NULL) {
		wlr_scene_node_raise_to_top(&lock->snapshot->node);
	}
	wlr_scene_node_set_enabled(
		&lock->compositor->session_lock_tree->node, true);

	lock->lock = wlr_lock;
	lock->locked = true;
	lock->focused = NULL;
	lock->lock_new_surface.notify = lock_handle_new_surface;
	wl_signal_add(&wlr_lock->events.new_surface, &lock->lock_new_surface);
	lock->lock_unlock.notify = lock_handle_unlock;
	wl_signal_add(&wlr_lock->events.unlock, &lock->lock_unlock);
	lock->lock_destroy.notify = lock_handle_destroy;
	wl_signal_add(&wlr_lock->events.destroy, &lock->lock_destroy);
	wlr_session_lock_v1_send_locked(wlr_lock);
}

static void manager_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_session_lock *lock =
		wl_container_of(listener, lock, manager_destroy);
	remove_lock_listeners(lock);
	destroy_snapshot(lock);
	destroy_lock_outputs(lock);
	wl_list_remove(&lock->new_lock.link);
	wl_list_remove(&lock->manager_destroy.link);
	lock->manager = NULL;
}

bool sweets_session_lock_init(struct sweets_compositor *compositor) {
	struct sweets_session_lock *lock = calloc(1, sizeof(*lock));
	if (lock == NULL) {
		return false;
	}
	lock->compositor = compositor;
	wl_list_init(&lock->outputs);
	lock->manager =
		wlr_session_lock_manager_v1_create(compositor->wl_display);
	if (lock->manager == NULL) {
		free(lock);
		return false;
	}

	lock->new_lock.notify = manager_handle_new_lock;
	wl_signal_add(&lock->manager->events.new_lock, &lock->new_lock);
	lock->manager_destroy.notify = manager_handle_destroy;
	wl_signal_add(&lock->manager->events.destroy, &lock->manager_destroy);
	compositor->session_lock = lock;
	return true;
}

void sweets_session_lock_finish(struct sweets_session_lock *lock) {
	if (lock == NULL) {
		return;
	}
	remove_lock_listeners(lock);
	destroy_snapshot(lock);
	destroy_lock_outputs(lock);
	if (lock->manager != NULL) {
		wl_list_remove(&lock->new_lock.link);
		wl_list_remove(&lock->manager_destroy.link);
		lock->manager = NULL;
	}
	lock->compositor->session_lock = NULL;
	free(lock);
}

bool sweets_session_lock_active(const struct sweets_compositor *compositor) {
	return compositor != NULL && compositor->session_lock != NULL &&
	       compositor->session_lock->locked;
}

struct wl_global *sweets_session_lock_global(
	const struct sweets_compositor *compositor) {
	if (compositor == NULL || compositor->session_lock == NULL ||
		compositor->session_lock->manager == NULL) {
		return NULL;
	}
	return compositor->session_lock->manager->global;
}

bool sweets_session_lock_add_output(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	if (!sweets_session_lock_active(compositor)) {
		return true;
	}
	if (!create_lock_output(compositor->session_lock, output)) {
		wlr_log(WLR_ERROR, "failed to lock new output");
		return false;
	}
	return true;
}

void sweets_session_lock_remove_output(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	if (compositor == NULL || compositor->session_lock == NULL) {
		return;
	}
	struct sweets_session_lock_output *lock_output =
		lock_output_for_output(compositor->session_lock, output);
	if (lock_output != NULL) {
		lock_output_destroy(lock_output);
	}
}

void sweets_session_lock_reconfigure_output(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	if (!sweets_session_lock_active(compositor)) {
		return;
	}
	struct sweets_session_lock_output *lock_output =
		lock_output_for_output(compositor->session_lock, output);
	if (lock_output != NULL) {
		lock_output_reconfigure(lock_output);
	}
}
