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
#include "session/lock_internal.h"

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

void sweets_session_lock_destroy_snapshot(struct sweets_session_lock *lock) {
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
		sweets_session_lock_destroy_snapshot(lock);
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

static struct wlr_session_lock_surface_v1 *lock_output_surface(
	const struct sweets_session_lock_output *lock_output) {
	return lock_output->attachment.surface;
}

static void focus_first_mapped(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output;
	wl_list_for_each (lock_output, &lock->outputs, link) {
		struct wlr_session_lock_surface_v1 *surface =
			lock_output_surface(lock_output);
		if (surface != NULL && surface->surface->mapped) {
			focus_surface(lock, surface->surface);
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
	struct wlr_session_lock_surface_v1 *surface =
		lock_output_surface(lock_output);
	if (surface != NULL) {
		wlr_session_lock_surface_v1_configure(
			surface, box.width, box.height);
	}
}

static void lock_output_destroy(
	struct sweets_session_lock_output *lock_output) {
	struct wlr_session_lock_surface_v1 *surface =
		lock_output_surface(lock_output);
	struct wlr_surface *old_surface =
		surface != NULL ? surface->surface : NULL;
	sweets_lock_surface_detach(&lock_output->attachment);
	refocus_if_needed(lock_output, old_surface);
	wl_list_remove(&lock_output->link);
	wlr_scene_node_destroy(&lock_output->tree->node);
	free(lock_output);
}

void sweets_session_lock_destroy_outputs(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output, *tmp;
	wl_list_for_each_safe (lock_output, tmp, &lock->outputs, link) {
		lock_output_destroy(lock_output);
	}
}

void sweets_session_lock_abandon_surfaces(struct sweets_session_lock *lock) {
	struct sweets_session_lock_output *lock_output;
	wl_list_for_each (lock_output, &lock->outputs, link) {
		sweets_lock_surface_detach(&lock_output->attachment);
	}
	focus_surface(lock, NULL);
}

static struct sweets_session_lock_output *lock_output_from_attachment(
	struct sweets_lock_surface_attachment *attachment) {
	struct sweets_session_lock_output *lock_output = NULL;
	return wl_container_of(attachment, lock_output, attachment);
}

static void lock_surface_handle_map(struct wl_listener *listener, void *data) {
	struct sweets_lock_surface_attachment *attachment = NULL;
	attachment = wl_container_of(listener, attachment, map);
	struct sweets_session_lock_output *lock_output =
		lock_output_from_attachment(attachment);
	reveal_lock_output(lock_output);
	if (lock_output->lock->focused == NULL) {
		focus_surface(lock_output->lock, attachment->surface->surface);
	}
}

static void lock_surface_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_lock_surface_attachment *attachment = NULL;
	attachment = wl_container_of(listener, attachment, destroy);
	struct sweets_session_lock_output *lock_output =
		lock_output_from_attachment(attachment);
	struct wlr_surface *old_surface = attachment->surface->surface;
	sweets_lock_surface_detach(attachment);
	refocus_if_needed(lock_output, old_surface);
}

void sweets_session_lock_handle_new_surface(
	struct wl_listener *listener, void *data) {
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
	if (lock_output == NULL || lock_output_surface(lock_output) != NULL) {
		wlr_log(WLR_ERROR, "invalid session lock surface");
		return;
	}

	if (!sweets_lock_surface_attach(&lock_output->attachment,
		    lock_output->tree, surface, lock_surface_handle_destroy,
		    lock_surface_handle_map)) {
		wlr_log(WLR_ERROR, "failed to create lock surface scene");
		wl_display_terminate(lock->compositor->wl_display);
		return;
	}
	lock_output_reconfigure(lock_output);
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

bool sweets_session_lock_create_outputs(struct sweets_session_lock *lock) {
	struct sweets_output *output;
	wl_list_for_each (output, &lock->compositor->outputs, link) {
		if (!create_lock_output(lock, output)) {
			return false;
		}
	}
	return true;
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
