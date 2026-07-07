#include <stdlib.h>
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

bool sweets_binding_parse_sequence(const char *spec, uint32_t mod_key,
	struct sweets_key_combo **sequence_out, size_t *sequence_length_out) {
	if (spec == NULL || sequence_out == NULL ||
		sequence_length_out == NULL) {
		return false;
	}

	char *copy = strdup(spec);
	if (copy == NULL) {
		return false;
	}
	struct sweets_key_combo parsed[SWEETS_MAX_KEY_SEQUENCE_STEPS];
	size_t count = 0;
	char *save = NULL;
	for (char *combo = strtok_r(copy, " \t\r\n", &save); combo != NULL;
		combo = strtok_r(NULL, " \t\r\n", &save)) {
		if (count == SWEETS_MAX_KEY_SEQUENCE_STEPS ||
			!sweets_binding_parse(combo, mod_key,
				&parsed[count].modifiers,
				&parsed[count].keysym)) {
			free(copy);
			return false;
		}
		count++;
	}
	free(copy);
	if (count == 0) {
		return false;
	}

	struct sweets_key_combo *sequence = malloc(count * sizeof(*sequence));
	if (sequence == NULL) {
		return false;
	}
	memcpy(sequence, parsed, count * sizeof(*sequence));
	*sequence_out = sequence;
	*sequence_length_out = count;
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
	if (strcasecmp(name, "dismiss_error") == 0) {
		return SWEETS_ACTION_DISMISS_ERROR;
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
	if (strcasecmp(name, "move_eject_left") == 0) {
		return SWEETS_ACTION_MOVE_EJECT_LEFT;
	}
	if (strcasecmp(name, "move_eject_right") == 0) {
		return SWEETS_ACTION_MOVE_EJECT_RIGHT;
	}
	if (strcasecmp(name, "move_eject_up") == 0) {
		return SWEETS_ACTION_MOVE_EJECT_UP;
	}
	if (strcasecmp(name, "move_eject_down") == 0) {
		return SWEETS_ACTION_MOVE_EJECT_DOWN;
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
	if (strcasecmp(name, "minimize") == 0) {
		return SWEETS_ACTION_MINIMIZE;
	}
	if (strcasecmp(name, "unminimize") == 0 ||
		strcasecmp(name, "restore") == 0) {
		return SWEETS_ACTION_UNMINIMIZE;
	}
	if (strcasecmp(name, "workspace") == 0) {
		return SWEETS_ACTION_WORKSPACE_SWITCH;
	}
	if (strcasecmp(name, "workspace_move") == 0) {
		return SWEETS_ACTION_WORKSPACE_MOVE;
	}
	if (strcasecmp(name, "special_toggle") == 0 ||
		strcasecmp(name, "scratchpad_toggle") == 0) {
		return SWEETS_ACTION_SPECIAL_TOGGLE;
	}
	if (strcasecmp(name, "special_move") == 0 ||
		strcasecmp(name, "scratchpad_move") == 0) {
		return SWEETS_ACTION_SPECIAL_MOVE;
	}
	if (strcasecmp(name, "resize_grow") == 0) {
		return SWEETS_ACTION_RESIZE_GROW;
	}
	if (strcasecmp(name, "resize_shrink") == 0) {
		return SWEETS_ACTION_RESIZE_SHRINK;
	}
	if (strcasecmp(name, "resize_grow_vertical") == 0) {
		return SWEETS_ACTION_RESIZE_GROW_VERTICAL;
	}
	if (strcasecmp(name, "resize_shrink_vertical") == 0) {
		return SWEETS_ACTION_RESIZE_SHRINK_VERTICAL;
	}
	if (strcasecmp(name, "layout") == 0) {
		return SWEETS_ACTION_LAYOUT_SET;
	}
	if (strcasecmp(name, "cycle_layout") == 0) {
		return SWEETS_ACTION_LAYOUT_CYCLE;
	}
	if (strcasecmp(name, "master_position") == 0) {
		return SWEETS_ACTION_MASTER_POSITION_SET;
	}
	if (strcasecmp(name, "cycle_master_position") == 0) {
		return SWEETS_ACTION_MASTER_POSITION_CYCLE;
	}
	if (strcasecmp(name, "grid_balance") == 0 ||
		strcasecmp(name, "balance") == 0) {
		return SWEETS_ACTION_GRID_BALANCE;
	}
	if (strcasecmp(name, "group") == 0 ||
		strcasecmp(name, "toggle_group") == 0) {
		return SWEETS_ACTION_GROUP_TOGGLE;
	}
	if (strcasecmp(name, "cycle_tab") == 0) {
		return SWEETS_ACTION_TAB_CYCLE;
	}
	if (strcasecmp(name, "move_tab") == 0) {
		return SWEETS_ACTION_TAB_MOVE;
	}
	if (strcasecmp(name, "eject") == 0 ||
		strcasecmp(name, "tab_eject") == 0) {
		return SWEETS_ACTION_TAB_EJECT;
	}
	return SWEETS_ACTION_NONE;
}

bool sweets_switch_binding_parse(const char *spec,
	enum sweets_switch_type *type_out, bool *enabled_out) {
	if (spec == NULL || type_out == NULL || enabled_out == NULL) {
		return false;
	}
	const char *separator = strchr(spec, ':');
	if (separator == NULL || separator == spec || separator[1] == '\0' ||
		strchr(separator + 1, ':') != NULL) {
		return false;
	}

	size_t type_len = (size_t)(separator - spec);
	if (type_len == strlen("lid") &&
		strncasecmp(spec, "lid", type_len) == 0) {
		*type_out = SWEETS_SWITCH_LID;
	} else if (type_len == strlen("tablet_mode") &&
		   strncasecmp(spec, "tablet_mode", type_len) == 0) {
		*type_out = SWEETS_SWITCH_TABLET_MODE;
	} else if (type_len == strlen("keypad_slide") &&
		   strncasecmp(spec, "keypad_slide", type_len) == 0) {
		*type_out = SWEETS_SWITCH_KEYPAD_SLIDE;
	} else {
		return false;
	}

	const char *state = separator + 1;
	if (strcasecmp(state, "on") == 0 ||
		(*type_out == SWEETS_SWITCH_LID &&
			strcasecmp(state, "closed") == 0)) {
		*enabled_out = true;
		return true;
	}
	if (strcasecmp(state, "off") == 0 ||
		(*type_out == SWEETS_SWITCH_LID &&
			strcasecmp(state, "open") == 0)) {
		*enabled_out = false;
		return true;
	}
	return false;
}
