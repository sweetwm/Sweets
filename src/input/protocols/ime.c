#include "input/protocols/ime.h"

#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_input_method_v2.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_text_input_v3.h>
#include <wlr/types/wlr_virtual_keyboard_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/protocols/ime_internal.h"

static bool same_client(struct wl_resource *a, struct wl_resource *b) {
	return a != NULL && b != NULL &&
	       wl_resource_get_client(a) == wl_resource_get_client(b);
}

static bool keyboard_from_input_method(
	struct sweets_keyboard *keyboard, struct wlr_input_method_v2 *method) {
	if (keyboard == NULL || method == NULL) {
		return false;
	}
	struct wlr_virtual_keyboard_v1 *virtual_keyboard =
		wlr_input_device_get_virtual_keyboard(
			&keyboard->wlr_keyboard->base);
	return virtual_keyboard != NULL &&
	       same_client(virtual_keyboard->resource, method->resource);
}

static bool text_input_matches_focus(
	struct sweets_ime *ime, struct wlr_text_input_v3 *input) {
	return ime->input_method != NULL && ime->focused_surface != NULL &&
	       input->seat == ime->seat->wlr_seat &&
	       same_client(input->resource, ime->focused_surface->resource);
}

static struct sweets_ime_text_input *active_text_input(struct sweets_ime *ime) {
	if (ime->input_method == NULL) {
		return NULL;
	}
	struct sweets_ime_text_input *text_input;
	wl_list_for_each (text_input, &ime->text_inputs, link) {
		if (text_input->input->focused_surface != NULL &&
			text_input->input->current_enabled) {
			return text_input;
		}
	}
	return NULL;
}

static void update_active_text_input(struct sweets_ime *ime) {
	struct sweets_ime_text_input *text_input = active_text_input(ime);
	if (ime->input_method != NULL && ime->active_text_input != text_input) {
		if (text_input != NULL) {
			wlr_input_method_v2_send_activate(ime->input_method);
		} else {
			wlr_input_method_v2_send_deactivate(ime->input_method);
		}
		wlr_input_method_v2_send_done(ime->input_method);
	}
	ime->active_text_input = text_input;
}

static void update_text_input_focus(struct sweets_ime *ime) {
	struct sweets_ime_text_input *text_input;
	wl_list_for_each (text_input, &ime->text_inputs, link) {
		struct wlr_text_input_v3 *input = text_input->input;
		struct wlr_surface *surface =
			text_input_matches_focus(ime, input)
				? ime->focused_surface
				: NULL;
		if (input->focused_surface == surface) {
			continue;
		}
		if (input->focused_surface != NULL) {
			wlr_text_input_v3_send_leave(input);
		}
		if (surface != NULL) {
			wlr_text_input_v3_send_enter(input, surface);
		}
	}
}

static void send_state_to_input_method(struct sweets_ime *ime) {
	if (ime->input_method == NULL || ime->active_text_input == NULL) {
		return;
	}
	struct wlr_input_method_v2 *input_method = ime->input_method;
	struct wlr_text_input_v3 *input = ime->active_text_input->input;
	if (input->active_features &
		WLR_TEXT_INPUT_V3_FEATURE_SURROUNDING_TEXT) {
		wlr_input_method_v2_send_surrounding_text(input_method,
			input->current.surrounding.text,
			input->current.surrounding.cursor,
			input->current.surrounding.anchor);
	}
	wlr_input_method_v2_send_text_change_cause(
		input_method, input->current.text_change_cause);
	if (input->active_features & WLR_TEXT_INPUT_V3_FEATURE_CONTENT_TYPE) {
		wlr_input_method_v2_send_content_type(input_method,
			input->current.content_type.hint,
			input->current.content_type.purpose);
	}
	wlr_input_method_v2_send_done(input_method);
}

static void text_input_handle_enable(struct wl_listener *listener, void *data) {
	struct sweets_ime_text_input *text_input =
		wl_container_of(listener, text_input, enable);
	update_active_text_input(text_input->ime);
	if (text_input->ime->active_text_input == text_input) {
		send_state_to_input_method(text_input->ime);
		sweets_ime_popups_update(text_input->ime);
	}
}

static void text_input_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_ime_text_input *text_input =
		wl_container_of(listener, text_input, commit);
	if (text_input->ime->active_text_input == text_input) {
		send_state_to_input_method(text_input->ime);
		sweets_ime_popups_update(text_input->ime);
	}
}

static void text_input_handle_disable(
	struct wl_listener *listener, void *data) {
	struct sweets_ime_text_input *text_input =
		wl_container_of(listener, text_input, disable);
	update_active_text_input(text_input->ime);
}

static void text_input_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_ime_text_input *text_input =
		wl_container_of(listener, text_input, destroy);
	struct sweets_ime *ime = text_input->ime;
	wl_list_remove(&text_input->enable.link);
	wl_list_remove(&text_input->commit.link);
	wl_list_remove(&text_input->disable.link);
	wl_list_remove(&text_input->destroy.link);
	wl_list_remove(&text_input->link);
	update_active_text_input(ime);
	free(text_input);
}

static void manager_handle_new_text_input(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime = wl_container_of(listener, ime, new_text_input);
	struct wlr_text_input_v3 *input = data;
	if (input->seat != ime->seat->wlr_seat) {
		return;
	}

	struct sweets_ime_text_input *text_input =
		calloc(1, sizeof(*text_input));
	if (text_input == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate text input relay");
		return;
	}
	text_input->ime = ime;
	text_input->input = input;
	text_input->enable.notify = text_input_handle_enable;
	wl_signal_add(&input->events.enable, &text_input->enable);
	text_input->commit.notify = text_input_handle_commit;
	wl_signal_add(&input->events.commit, &text_input->commit);
	text_input->disable.notify = text_input_handle_disable;
	wl_signal_add(&input->events.disable, &text_input->disable);
	text_input->destroy.notify = text_input_handle_destroy;
	wl_signal_add(&input->events.destroy, &text_input->destroy);
	wl_list_insert(&ime->text_inputs, &text_input->link);
	update_text_input_focus(ime);
}

static void input_method_handle_commit(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, input_method_commit);
	if (ime->input_method == NULL || ime->active_text_input == NULL) {
		return;
	}
	struct wlr_input_method_v2 *input_method = ime->input_method;
	struct wlr_text_input_v3 *input = ime->active_text_input->input;
	if (input_method->current.preedit.text != NULL) {
		wlr_text_input_v3_send_preedit_string(input,
			input_method->current.preedit.text,
			input_method->current.preedit.cursor_begin,
			input_method->current.preedit.cursor_end);
	}
	if (input_method->current.commit_text != NULL) {
		wlr_text_input_v3_send_commit_string(
			input, input_method->current.commit_text);
	}
	if (input_method->current.delete.before_length != 0 ||
		input_method->current.delete.after_length != 0) {
		wlr_text_input_v3_send_delete_surrounding_text(input,
			input_method->current.delete.before_length,
			input_method->current.delete.after_length);
	}
	wlr_text_input_v3_send_done(input);
}

static void keyboard_grab_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, keyboard_grab_destroy);
	wl_list_remove(&ime->keyboard_grab_destroy.link);
	ime->keyboard_grab_destroy_attached = false;

	struct wlr_input_method_keyboard_grab_v2 *grab = data;
	if (grab->keyboard != NULL) {
		wlr_seat_keyboard_notify_modifiers(
			ime->seat->wlr_seat, &grab->keyboard->modifiers);
	}
}

static void input_method_handle_grab_keyboard(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, input_method_grab_keyboard);
	struct wlr_input_method_keyboard_grab_v2 *grab = data;
	struct wlr_keyboard *keyboard =
		wlr_seat_get_keyboard(ime->seat->wlr_seat);
	if (ime->keyboard_grab_destroy_attached) {
		wl_list_remove(&ime->keyboard_grab_destroy.link);
		ime->keyboard_grab_destroy_attached = false;
	}
	if (keyboard != NULL) {
		wlr_input_method_keyboard_grab_v2_set_keyboard(grab, keyboard);
	}
	ime->keyboard_grab_destroy.notify = keyboard_grab_handle_destroy;
	wl_signal_add(&grab->events.destroy, &ime->keyboard_grab_destroy);
	ime->keyboard_grab_destroy_attached = true;
}

static void remove_input_method(struct sweets_ime *ime) {
	if (ime->input_method == NULL) {
		return;
	}
	if (ime->keyboard_grab_destroy_attached) {
		wl_list_remove(&ime->keyboard_grab_destroy.link);
		ime->keyboard_grab_destroy_attached = false;
	}
	wl_list_remove(&ime->input_method_commit.link);
	wl_list_remove(&ime->input_method_grab_keyboard.link);
	wl_list_remove(&ime->input_method_new_popup_surface.link);
	wl_list_remove(&ime->input_method_destroy.link);
	ime->input_method = NULL;
	ime->active_text_input = NULL;
	update_text_input_focus(ime);
	update_active_text_input(ime);
}

static void input_method_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, input_method_destroy);
	remove_input_method(ime);
}

static void manager_handle_new_input_method(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, new_input_method);
	struct wlr_input_method_v2 *input_method = data;
	if (input_method->seat != ime->seat->wlr_seat) {
		return;
	}
	if (ime->input_method != NULL) {
		wlr_log(WLR_INFO, "second input method requested seat0");
		wlr_input_method_v2_send_unavailable(input_method);
		return;
	}

	ime->input_method = input_method;
	ime->input_method_commit.notify = input_method_handle_commit;
	wl_signal_add(&input_method->events.commit, &ime->input_method_commit);
	ime->input_method_grab_keyboard.notify =
		input_method_handle_grab_keyboard;
	wl_signal_add(&input_method->events.grab_keyboard,
		&ime->input_method_grab_keyboard);
	ime->input_method_new_popup_surface.notify =
		sweets_ime_popup_handle_new;
	wl_signal_add(&input_method->events.new_popup_surface,
		&ime->input_method_new_popup_surface);
	ime->input_method_destroy.notify = input_method_handle_destroy;
	wl_signal_add(
		&input_method->events.destroy, &ime->input_method_destroy);

	update_text_input_focus(ime);
	update_active_text_input(ime);
}

static void focused_surface_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, focused_surface_destroy);
	sweets_ime_set_focus(ime->seat, NULL);
}

bool sweets_ime_init(struct sweets_compositor *compositor) {
	compositor->text_input_manager =
		wlr_text_input_manager_v3_create(compositor->wl_display);
	if (compositor->text_input_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create text-input manager");
		return false;
	}
	compositor->input_method_manager =
		wlr_input_method_manager_v2_create(compositor->wl_display);
	if (compositor->input_method_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create input-method manager");
		return false;
	}

	struct sweets_ime *ime = calloc(1, sizeof(*ime));
	if (ime == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate input method relay");
		return false;
	}
	ime->seat = compositor->seat;
	wl_list_init(&ime->text_inputs);
	wl_list_init(&ime->popups);
	ime->popup_tree = wlr_scene_tree_create(&compositor->scene->tree);
	if (ime->popup_tree == NULL) {
		free(ime);
		wlr_log(WLR_ERROR, "failed to create input method popup tree");
		return false;
	}
	ime->focused_surface_destroy.notify = focused_surface_handle_destroy;
	ime->new_text_input.notify = manager_handle_new_text_input;
	wl_signal_add(&compositor->text_input_manager->events.new_text_input,
		&ime->new_text_input);
	ime->new_input_method.notify = manager_handle_new_input_method;
	wl_signal_add(
		&compositor->input_method_manager->events.new_input_method,
		&ime->new_input_method);
	ime->manager_listeners_attached = true;

	compositor->seat->ime = ime;
	sweets_ime_raise_popup_tree(ime);
	return true;
}

void sweets_ime_finish(struct sweets_compositor *compositor) {
	if (compositor == NULL || compositor->seat == NULL ||
		compositor->seat->ime == NULL) {
		return;
	}
	struct sweets_ime *ime = compositor->seat->ime;
	sweets_ime_set_focus(ime->seat, NULL);
	remove_input_method(ime);
	if (ime->manager_listeners_attached) {
		wl_list_remove(&ime->new_text_input.link);
		wl_list_remove(&ime->new_input_method.link);
		ime->manager_listeners_attached = false;
	}
	sweets_ime_popups_finish(ime);
	struct sweets_ime_text_input *text_input, *text_tmp;
	wl_list_for_each_safe (text_input, text_tmp, &ime->text_inputs, link) {
		wl_list_remove(&text_input->enable.link);
		wl_list_remove(&text_input->commit.link);
		wl_list_remove(&text_input->disable.link);
		wl_list_remove(&text_input->destroy.link);
		wl_list_remove(&text_input->link);
		free(text_input);
	}
	wlr_scene_node_destroy(&ime->popup_tree->node);
	compositor->seat->ime = NULL;
	compositor->text_input_manager = NULL;
	compositor->input_method_manager = NULL;
	free(ime);
}

void sweets_ime_set_focus(
	struct sweets_seat *seat, struct wlr_surface *surface) {
	if (seat == NULL || seat->ime == NULL) {
		return;
	}
	struct sweets_ime *ime = seat->ime;
	if (ime->focused_surface == surface) {
		return;
	}
	if (ime->focused_surface_destroy_attached) {
		wl_list_remove(&ime->focused_surface_destroy.link);
		ime->focused_surface_destroy_attached = false;
	}
	ime->focused_surface = surface;
	if (surface != NULL) {
		wl_signal_add(&surface->events.destroy,
			&ime->focused_surface_destroy);
		ime->focused_surface_destroy_attached = true;
	}
	update_text_input_focus(ime);
	update_active_text_input(ime);
	sweets_ime_popups_update(ime);
}

bool sweets_ime_forward_key(struct sweets_keyboard *keyboard,
	struct wlr_keyboard_key_event *event) {
	if (keyboard == NULL || keyboard->seat == NULL ||
		keyboard->seat->ime == NULL) {
		return false;
	}
	struct sweets_ime *ime = keyboard->seat->ime;
	if (ime->input_method == NULL ||
		ime->input_method->keyboard_grab == NULL ||
		keyboard_from_input_method(keyboard, ime->input_method)) {
		return false;
	}
	struct wlr_input_method_keyboard_grab_v2 *grab =
		ime->input_method->keyboard_grab;
	wlr_input_method_keyboard_grab_v2_set_keyboard(
		grab, keyboard->wlr_keyboard);
	wlr_input_method_keyboard_grab_v2_send_key(
		grab, event->time_msec, event->keycode, event->state);
	return true;
}

bool sweets_ime_forward_modifiers(struct sweets_keyboard *keyboard) {
	if (keyboard == NULL || keyboard->seat == NULL ||
		keyboard->seat->ime == NULL) {
		return false;
	}
	struct sweets_ime *ime = keyboard->seat->ime;
	if (ime->input_method == NULL ||
		ime->input_method->keyboard_grab == NULL ||
		keyboard_from_input_method(keyboard, ime->input_method)) {
		return false;
	}
	struct wlr_input_method_keyboard_grab_v2 *grab =
		ime->input_method->keyboard_grab;
	wlr_input_method_keyboard_grab_v2_set_keyboard(
		grab, keyboard->wlr_keyboard);
	wlr_input_method_keyboard_grab_v2_send_modifiers(
		grab, &keyboard->wlr_keyboard->modifiers);
	return true;
}
