#include "session/lock.h"

#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_session_lock_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "session/lock_internal.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void remove_lock_listeners(struct sweets_session_lock *lock) {
	if (lock->lock == NULL) {
		return;
	}
	wl_list_remove(&lock->lock_new_surface.link);
	wl_list_remove(&lock->lock_unlock.link);
	wl_list_remove(&lock->lock_destroy.link);
	lock->lock = NULL;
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
	sweets_session_lock_destroy_outputs(lock);
	sweets_session_lock_destroy_snapshot(lock);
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
	sweets_session_lock_abandon_surfaces(lock);
	// Drop the frozen desktop so orphaned outputs fall back to black covers
	sweets_session_lock_destroy_snapshot(lock);
	lock->abandoned = true;
	wlr_log(WLR_ERROR,
		"session lock client disappeared; keeping session locked");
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
		sweets_session_lock_destroy_outputs(lock);
		sweets_session_lock_destroy_snapshot(lock);
		lock->locked = false;
		lock->abandoned = false;
	}

	lock->snapshot =
		sweets_scene_snapshot(&lock->compositor->scene->tree.node,
			lock->compositor->session_lock_tree);
	deactivate_focused_view(lock->compositor);
	if (!sweets_session_lock_create_outputs(lock)) {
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
	lock->lock_new_surface.notify = sweets_session_lock_handle_new_surface;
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
	sweets_session_lock_destroy_snapshot(lock);
	sweets_session_lock_destroy_outputs(lock);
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
	sweets_session_lock_destroy_snapshot(lock);
	sweets_session_lock_destroy_outputs(lock);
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
