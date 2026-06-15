#ifndef SWEETS_CONFIG_BINDING_H
#define SWEETS_CONFIG_BINDING_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

#include "config/config.h"

// Modifier name ("super"/"shift"/"ctrl"/"alt") to wlr mask, or 0 if unknown
uint32_t sweets_modifier_from_name(const char *name);

// Parse a spec like "MOD+Shift+Return" into mask+keysym. "MOD" expands to
// `mod_key`; keysym match is case-insensitive. False on failure
bool sweets_binding_parse(const char *spec, uint32_t mod_key,
	uint32_t *modifiers_out, xkb_keysym_t *keysym_out);

// Map an action name to its enum, or SWEETS_ACTION_NONE if unknown.
enum sweets_action sweets_action_from_name(const char *name);

#endif
