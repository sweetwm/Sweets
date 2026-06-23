#ifndef SWEETS_CONFIG_BINDING_H
#define SWEETS_CONFIG_BINDING_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

#include "config/config.h"

// Modifier name ("super"/"shift"/"ctrl"/"alt") to wlr mask, or 0 if unknown
uint32_t sweets_modifier_from_name(const char *name);

// Single wlr modifier mask to its display name, "UNKNOWN" if unrecognized
const char *sweets_modifier_name(uint32_t modifier);

// Parse one key combo like "MOD+Shift+Return" into mask+keysym
// "MOD" expands to `mod_key`
bool sweets_binding_parse(const char *spec, uint32_t mod_key,
	uint32_t *modifiers_out, xkb_keysym_t *keysym_out);

// Parse whitespace-separated key combos, such as "MOD+b f"
// The returned sequence is owned by the caller
bool sweets_binding_parse_sequence(const char *spec, uint32_t mod_key,
	struct sweets_key_combo **sequence_out, size_t *sequence_length_out);

// Map an action name to its enum, or SWEETS_ACTION_NONE if unknown
enum sweets_action sweets_action_from_name(const char *name);

// Parse a switch spec like "lid:closed" or "tablet_mode:on"
bool sweets_switch_binding_parse(
	const char *spec, enum sweets_switch_type *type_out, bool *enabled_out);

#endif
