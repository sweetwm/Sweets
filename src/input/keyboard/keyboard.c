#include <stdlib.h>
#include <wayland-server-protocol.h>
#include <wlr/backend/session.h>
#include <wlr/interfaces/wlr_keyboard.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_virtual_keyboard_v1.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon-keysyms.h>
#include <xkbcommon/xkbcommon-names.h>
#include <xkbcommon/xkbcommon.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/log.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "input/protocols/ime.h"
#include "input/protocols/shortcuts_inhibit.h"
#include "session/idle.h"
#include "session/lock.h"

// --- lifecycle ---

static struct wlr_keyboard *fallback_keyboard(struct sweets_seat *seat) {
	if (wl_list_empty(&seat->keyboards)) {
		return NULL;
	}
	struct sweets_keyboard *fallback;
	fallback = wl_container_of(seat->keyboards.next, fallback, link);
	return fallback->wlr_keyboard;
}

void sweets_keyboard_destroy(struct sweets_keyboard *keyboard) {
	struct sweets_seat *seat = keyboard->seat;
	bool was_active =
		wlr_seat_get_keyboard(seat->wlr_seat) == keyboard->wlr_keyboard;

	wl_list_remove(&keyboard->modifiers.link);
	wl_list_remove(&keyboard->key.link);
	wl_list_remove(&keyboard->destroy.link);
	wl_list_remove(&keyboard->link);
	if (was_active) {
		// Detach wlroots before the device destroy continues
		wlr_seat_set_keyboard(seat->wlr_seat, fallback_keyboard(seat));
	}
	sweets_seat_update_capabilities(seat);
	free(keyboard);
}

// --- configuration ---

static void keyboard_apply_numlock(struct wlr_keyboard *wlr_keyboard, bool on) {
	if (wlr_keyboard->keymap == NULL) {
		return;
	}
	xkb_mod_index_t num_idx = xkb_keymap_mod_get_index(
		wlr_keyboard->keymap, XKB_MOD_NAME_NUM);
	if (num_idx == XKB_MOD_INVALID) {
		return;
	}
	xkb_mod_mask_t locked = wlr_keyboard->modifiers.locked;
	if (on) {
		locked |= (xkb_mod_mask_t)1 << num_idx;
	} else {
		locked &= ~((xkb_mod_mask_t)1 << num_idx);
	}
	wlr_keyboard_notify_modifiers(wlr_keyboard,
		wlr_keyboard->modifiers.depressed,
		wlr_keyboard->modifiers.latched, locked,
		wlr_keyboard->modifiers.group);
}

static struct xkb_keymap *keyboard_compile_keymap(
	const struct sweets_config *config) {
	struct xkb_rule_names names = {
		.rules = config->keyboard_rules,
		.model = config->keyboard_model,
		.layout = config->keyboard_layout,
		.variant = config->keyboard_variant,
		.options = config->keyboard_options,
	};
	struct xkb_context *context = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
	if (context == NULL) {
		return NULL;
	}
	struct xkb_keymap *keymap = xkb_keymap_new_from_names(
		context, &names, XKB_KEYMAP_COMPILE_NO_FLAGS);
	xkb_context_unref(context);
	return keymap;
}

static void keyboard_apply_config(struct sweets_keyboard *keyboard,
	const struct sweets_config *config, struct xkb_keymap *keymap) {
	if (keymap != NULL) {
		wlr_keyboard_set_keymap(keyboard->wlr_keyboard, keymap);
	}
	wlr_keyboard_set_repeat_info(keyboard->wlr_keyboard,
		config->keyboard_repeat_rate, config->keyboard_repeat_delay);
	keyboard_apply_numlock(
		keyboard->wlr_keyboard, config->keyboard_numlock);
}

// --- input events ---

static void keyboard_handle_modifiers(
	struct wl_listener *listener, void *data) {
	struct sweets_keyboard *keyboard =
		wl_container_of(listener, keyboard, modifiers);
	struct wlr_seat *seat = keyboard->seat->wlr_seat;
	// Route modifier state through this keyboard's slot on the seat
	wlr_seat_set_keyboard(seat, keyboard->wlr_keyboard);
	if (!sweets_session_lock_active(keyboard->seat->compositor) &&
		sweets_ime_forward_modifiers(keyboard)) {
		return;
	}
	wlr_seat_keyboard_notify_modifiers(
		seat, &keyboard->wlr_keyboard->modifiers);
}

static void keyboard_handle_key(struct wl_listener *listener, void *data) {
	struct sweets_keyboard *keyboard =
		wl_container_of(listener, keyboard, key);
	struct wlr_keyboard_key_event *event = data;
	struct wlr_keyboard *wlr_keyboard = keyboard->wlr_keyboard;
	struct wlr_seat *seat = keyboard->seat->wlr_seat;
	sweets_idle_notify_activity(keyboard->seat);

	// TTY switching via Ctrl+Alt+Fn — always handled, even under lock
	if (event->state == WL_KEYBOARD_KEY_STATE_PRESSED) {
		uint32_t keycode = event->keycode + 8;
		const xkb_keysym_t *syms;
		int nsyms = xkb_state_key_get_syms(
			wlr_keyboard->xkb_state, keycode, &syms);
		for (int i = 0; i < nsyms; i++) {
			if (syms[i] >= XKB_KEY_XF86Switch_VT_1 &&
				syms[i] <= XKB_KEY_XF86Switch_VT_12) {
				struct wlr_session *session =
					keyboard->seat->compositor->session;
				if (session != NULL) {
					unsigned vt = syms[i] -
						      XKB_KEY_XF86Switch_VT_1 +
						      1;
					wlr_session_change_vt(session, vt);
				}
				return;
			}
		}
	}

	bool handled = false;
	if (!sweets_session_lock_active(keyboard->seat->compositor) &&
		!sweets_shortcuts_inhibited(keyboard->seat) &&
		event->state == WL_KEYBOARD_KEY_STATE_PRESSED) {
		uint32_t modifiers = wlr_keyboard_get_modifiers(wlr_keyboard);
		// +8: libinput-to-xkb keycode offset
		// Level-0 keysyms keep Shift in the modifier mask
		uint32_t keycode = event->keycode + 8;
		xkb_layout_index_t layout = xkb_state_key_get_layout(
			wlr_keyboard->xkb_state, keycode);
		const xkb_keysym_t *syms;
		int nsyms = xkb_keymap_key_get_syms_by_level(
			wlr_keyboard->keymap, keycode, layout, 0, &syms);
		for (int i = 0; i < nsyms && !handled; i++) {
			handled = sweets_keybinding_dispatch(
				keyboard->seat->compositor, syms[i], modifiers);
		}
	}

	if (!handled) {
		wlr_seat_set_keyboard(seat, wlr_keyboard);
		if (sweets_session_lock_active(keyboard->seat->compositor) ||
			!sweets_ime_forward_key(keyboard, event)) {
			wlr_seat_keyboard_notify_key(seat, event->time_msec,
				event->keycode, event->state);
		}
	}
}

static void keyboard_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_keyboard *keyboard =
		wl_container_of(listener, keyboard, destroy);
	sweets_keyboard_destroy(keyboard);
}

// --- creation ---

void sweets_keyboard_create(
	struct sweets_seat *seat, struct wlr_input_device *device) {
	struct wlr_keyboard *wlr_keyboard =
		wlr_keyboard_from_input_device(device);

	struct sweets_keyboard *keyboard = calloc(1, sizeof(*keyboard));
	if (keyboard == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate keyboard");
		return;
	}
	keyboard->seat = seat;
	keyboard->wlr_keyboard = wlr_keyboard;
	keyboard->is_virtual =
		wlr_input_device_get_virtual_keyboard(device) != NULL;

	struct sweets_config *config = seat->compositor->config;
	if (!keyboard->is_virtual) {
		struct xkb_keymap *keymap = keyboard_compile_keymap(config);
		if (keymap != NULL) {
			keyboard_apply_config(keyboard, config, keymap);
			xkb_keymap_unref(keymap);
		} else {
			// Recoverable: keep the backend's default keymap
			sweets_log_warn(
				"failed to compile configured XKB keymap; "
				"keeping backend default");
		}
	}

	keyboard->modifiers.notify = keyboard_handle_modifiers;
	wl_signal_add(&wlr_keyboard->events.modifiers, &keyboard->modifiers);
	keyboard->key.notify = keyboard_handle_key;
	wl_signal_add(&wlr_keyboard->events.key, &keyboard->key);
	keyboard->destroy.notify = keyboard_handle_destroy;
	wl_signal_add(&device->events.destroy, &keyboard->destroy);

	wlr_seat_set_keyboard(seat->wlr_seat, wlr_keyboard);
	wl_list_insert(&seat->keyboards, &keyboard->link);

	wlr_log(WLR_INFO, "new keyboard %s", device->name);
}

// --- config reload ---

void sweets_keyboard_apply_config(struct sweets_compositor *compositor) {
	struct sweets_seat *seat = compositor->seat;
	if (seat == NULL) {
		return;
	}
	struct sweets_config *config = compositor->config;
	struct xkb_keymap *keymap = keyboard_compile_keymap(config);
	if (keymap == NULL) {
		sweets_log_warn("failed to compile configured XKB keymap; "
				"keeping existing keymaps");
	}
	struct sweets_keyboard *keyboard;
	wl_list_for_each (keyboard, &seat->keyboards, link) {
		if (keyboard->is_virtual) {
			continue;
		}
		keyboard_apply_config(keyboard, config, keymap);
	}
	if (keymap != NULL) {
		xkb_keymap_unref(keymap);
	}
}
