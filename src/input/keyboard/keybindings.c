#include <stddef.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/util/log.h>

#include "action/action.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"

// Modifiers that matter for matching; lock keys (Caps/Num) are ignored
#define SWEETS_BINDING_MODS                                                    \
	(WLR_MODIFIER_SHIFT | WLR_MODIFIER_CTRL | WLR_MODIFIER_ALT |           \
		WLR_MODIFIER_LOGO)
#define SWEETS_KEY_SEQUENCE_TIMEOUT_MS 1000

static int handle_key_sequence_timeout(void *data) {
	struct sweets_seat *seat = data;
	seat->key_sequence.length = 0;
	return 0;
}

bool sweets_keybindings_init(struct sweets_seat *seat) {
	seat->key_sequence.timer =
		wl_event_loop_add_timer(seat->compositor->event_loop,
			handle_key_sequence_timeout, seat);
	if (seat->key_sequence.timer == NULL) {
		wlr_log(WLR_ERROR, "failed to create key sequence timer");
		return false;
	}
	return true;
}

void sweets_keybindings_finish(struct sweets_seat *seat) {
	if (seat->key_sequence.timer != NULL) {
		wl_event_source_remove(seat->key_sequence.timer);
		seat->key_sequence.timer = NULL;
	}
	seat->key_sequence.length = 0;
}

void sweets_keybindings_reset(struct sweets_compositor *compositor) {
	if (compositor == NULL || compositor->seat == NULL) {
		return;
	}
	struct sweets_seat *seat = compositor->seat;
	seat->key_sequence.length = 0;
	if (seat->key_sequence.timer != NULL) {
		wl_event_source_timer_update(seat->key_sequence.timer, 0);
	}
}

static void run_action(struct sweets_compositor *compositor,
	const struct sweets_keybinding *binding) {
	sweets_action_run(compositor, binding->action, binding->arg,
		binding->spawn_command);
}

static bool sequence_prefix_matches(const struct sweets_keybinding *binding,
	const struct sweets_seat *seat) {
	if (binding->sequence_length <= seat->key_sequence.length) {
		return false;
	}
	for (size_t i = 0; i < seat->key_sequence.length; i++) {
		const struct sweets_key_combo *combo = &binding->sequence[i];
		if (combo->modifiers != seat->key_sequence.modifiers[i] ||
			combo->keysym != seat->key_sequence.keysyms[i]) {
			return false;
		}
	}
	return true;
}

bool sweets_keybinding_dispatch(struct sweets_compositor *compositor,
	xkb_keysym_t sym, uint32_t modifiers) {
	uint32_t mods = modifiers & SWEETS_BINDING_MODS;
	struct sweets_config *config = compositor->config;
	struct sweets_seat *seat = compositor->seat;
	bool waiting = false;
	for (size_t i = 0; i < config->binding_count; i++) {
		struct sweets_keybinding *binding = &config->bindings[i];
		if (!sequence_prefix_matches(binding, seat)) {
			continue;
		}
		const struct sweets_key_combo *combo =
			&binding->sequence[seat->key_sequence.length];
		if (combo->keysym != sym || combo->modifiers != mods) {
			continue;
		}
		if (binding->sequence_length == seat->key_sequence.length + 1) {
			run_action(compositor, binding);
			sweets_keybindings_reset(compositor);
			return true;
		}
		waiting = true;
	}
	if (waiting) {
		if (seat->key_sequence.length ==
			SWEETS_MAX_KEY_SEQUENCE_STEPS) {
			sweets_keybindings_reset(compositor);
			return true;
		}
		size_t step = seat->key_sequence.length++;
		seat->key_sequence.modifiers[step] = mods;
		seat->key_sequence.keysyms[step] = sym;
		wl_event_source_timer_update(seat->key_sequence.timer,
			SWEETS_KEY_SEQUENCE_TIMEOUT_MS);
		return true;
	}
	if (seat->key_sequence.length != 0) {
		sweets_keybindings_reset(compositor);
		return true;
	}
	return false;
}
