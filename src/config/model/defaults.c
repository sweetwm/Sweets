#include <stdlib.h>
#include <string.h>

#include <wlr/types/wlr_keyboard.h>
#include <xkbcommon/xkbcommon-keysyms.h>

#include "config/config.h"
#include "config/model/internal.h"

static bool add_binding(
	struct sweets_config *config, struct sweets_keybinding binding) {
	if (!sweets_config_add_binding(config, binding)) {
		free(binding.sequence);
		free(binding.spawn_command);
		return false;
	}
	return true;
}

static bool add_simple(struct sweets_config *config, uint32_t mods,
	xkb_keysym_t sym, enum sweets_action action, int arg) {
	struct sweets_key_combo *sequence = malloc(sizeof(*sequence));
	if (sequence == NULL) {
		return false;
	}
	*sequence = (struct sweets_key_combo){
		.modifiers = mods,
		.keysym = sym,
	};
	struct sweets_keybinding binding = {
		.sequence = sequence,
		.sequence_length = 1,
		.action = action,
		.arg = arg,
	};
	return add_binding(config, binding);
}

bool sweets_config_add_emergency_bindings(struct sweets_config *config) {
	uint32_t mod = config->mod_key;
	char *spawn_command = strdup("foot");
	if (spawn_command == NULL) {
		return false;
	}
	struct sweets_key_combo *sequence = malloc(sizeof(*sequence));
	if (sequence == NULL) {
		free(spawn_command);
		return false;
	}
	*sequence = (struct sweets_key_combo){
		.modifiers = mod,
		.keysym = XKB_KEY_Return,
	};
	struct sweets_keybinding spawn = {
		.sequence = sequence,
		.sequence_length = 1,
		.action = SWEETS_ACTION_SPAWN,
		.spawn_command = spawn_command,
	};
	if (!add_binding(config, spawn)) {
		return false;
	}

	if (!add_simple(config, mod, XKB_KEY_q, SWEETS_ACTION_CLOSE, 0) ||
		!add_simple(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_q,
			SWEETS_ACTION_QUIT, 0) ||
		!add_simple(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_r,
			SWEETS_ACTION_RELOAD, 0)) {
		return false;
	}
	return true;
}

struct sweets_config *sweets_config_default(void) {
	struct sweets_config *config = sweets_config_new_base();
	if (config != NULL && !sweets_config_add_emergency_bindings(config)) {
		sweets_config_destroy(config);
		return NULL;
	}
	return config;
}
