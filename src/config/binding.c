#include <string.h>
#include <strings.h>
#include <wlr/types/wlr_keyboard.h>

#include "config/binding.h"

uint32_t sweets_modifier_from_name(const char *name) {
	if (strcasecmp(name, "shift") == 0) {
		return WLR_MODIFIER_SHIFT;
	}
	if (strcasecmp(name, "ctrl") == 0 || strcasecmp(name, "control") == 0) {
		return WLR_MODIFIER_CTRL;
	}
	if (strcasecmp(name, "alt") == 0 || strcasecmp(name, "mod1") == 0) {
		return WLR_MODIFIER_ALT;
	}
	if (strcasecmp(name, "super") == 0 || strcasecmp(name, "logo") == 0 ||
		strcasecmp(name, "mod4") == 0) {
		return WLR_MODIFIER_LOGO;
	}
	return 0;
}

const char *sweets_modifier_name(uint32_t modifier) {
	switch (modifier) {
	case WLR_MODIFIER_SHIFT:
		return "SHIFT";
	case WLR_MODIFIER_CTRL:
		return "CTRL";
	case WLR_MODIFIER_ALT:
		return "ALT";
	case WLR_MODIFIER_LOGO:
		return "SUPER";
	default:
		return "UNKNOWN";
	}
}

bool sweets_binding_parse(const char *spec, uint32_t mod_key,
	uint32_t *modifiers_out, xkb_keysym_t *keysym_out) {
	char buf[128];
	if (spec == NULL) {
		return false;
	}
	size_t len = strlen(spec);
	if (len >= sizeof(buf)) {
		return false;
	}
	memcpy(buf, spec, len + 1);

	uint32_t modifiers = 0;
	xkb_keysym_t keysym = XKB_KEY_NoSymbol;
	char *save = NULL;
	for (char *tok = strtok_r(buf, "+", &save); tok != NULL;
		tok = strtok_r(NULL, "+", &save)) {
		if (strcasecmp(tok, "mod") == 0) {
			modifiers |= mod_key;
			continue;
		}
		uint32_t mod = sweets_modifier_from_name(tok);
		if (mod != 0) {
			modifiers |= mod;
			continue;
		}
		// First non-modifier token is the key itself
		keysym = xkb_keysym_from_name(tok, XKB_KEYSYM_CASE_INSENSITIVE);
	}

	if (keysym == XKB_KEY_NoSymbol) {
		return false;
	}
	*modifiers_out = modifiers;
	*keysym_out = keysym;
	return true;
}

enum sweets_action sweets_action_from_name(const char *name) {
	if (strcasecmp(name, "spawn") == 0) {
		return SWEETS_ACTION_SPAWN;
	}
	if (strcasecmp(name, "close") == 0) {
		return SWEETS_ACTION_CLOSE;
	}
	if (strcasecmp(name, "quit") == 0) {
		return SWEETS_ACTION_QUIT;
	}
	if (strcasecmp(name, "reload") == 0) {
		return SWEETS_ACTION_RELOAD;
	}
	if (strcasecmp(name, "focus_next") == 0) {
		return SWEETS_ACTION_FOCUS_NEXT;
	}
	if (strcasecmp(name, "focus_prev") == 0) {
		return SWEETS_ACTION_FOCUS_PREV;
	}
	if (strcasecmp(name, "focus_left") == 0) {
		return SWEETS_ACTION_FOCUS_LEFT;
	}
	if (strcasecmp(name, "focus_right") == 0) {
		return SWEETS_ACTION_FOCUS_RIGHT;
	}
	if (strcasecmp(name, "focus_up") == 0) {
		return SWEETS_ACTION_FOCUS_UP;
	}
	if (strcasecmp(name, "focus_down") == 0) {
		return SWEETS_ACTION_FOCUS_DOWN;
	}
	if (strcasecmp(name, "move_left") == 0) {
		return SWEETS_ACTION_MOVE_LEFT;
	}
	if (strcasecmp(name, "move_right") == 0) {
		return SWEETS_ACTION_MOVE_RIGHT;
	}
	if (strcasecmp(name, "move_up") == 0) {
		return SWEETS_ACTION_MOVE_UP;
	}
	if (strcasecmp(name, "move_down") == 0) {
		return SWEETS_ACTION_MOVE_DOWN;
	}
	if (strcasecmp(name, "toggle_floating") == 0) {
		return SWEETS_ACTION_TOGGLE_FLOATING;
	}
	if (strcasecmp(name, "fullscreen") == 0 ||
		strcasecmp(name, "toggle_fullscreen") == 0) {
		return SWEETS_ACTION_TOGGLE_FULLSCREEN;
	}
	if (strcasecmp(name, "maximize") == 0 ||
		strcasecmp(name, "toggle_maximize") == 0) {
		return SWEETS_ACTION_TOGGLE_MAXIMIZE;
	}
	if (strcasecmp(name, "workspace") == 0) {
		return SWEETS_ACTION_WORKSPACE_SWITCH;
	}
	if (strcasecmp(name, "workspace_move") == 0) {
		return SWEETS_ACTION_WORKSPACE_MOVE;
	}
	return SWEETS_ACTION_NONE;
}
