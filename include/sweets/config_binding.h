#ifndef SWEETS_CONFIG_BINDING_H
#define SWEETS_CONFIG_BINDING_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

#include "sweets/config.h"

// Map a single modifier name ("super"/"shift"/"ctrl"/"alt", case-insensitive)
// to its wlr mask, or 0 if unknown.
uint32_t sweets_modifier_from_name(const char *name);

// Parse a binding spec like "MOD+Shift+Return" into a modifier mask and keysym.
// "MOD" expands to `mod_key`. The keysym is matched case-insensitively, which
// pairs with the level-0 keysym matching used at dispatch. False on failure.
bool sweets_binding_parse(const char *spec, uint32_t mod_key,
	uint32_t *modifiers_out, xkb_keysym_t *keysym_out);

// Map an action name to its enum, or SWEETS_ACTION_NONE if unknown.
enum sweets_action sweets_action_from_name(const char *name);

#endif
