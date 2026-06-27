#ifndef SWEETS_CONFIG_BINDING_H
#define SWEETS_CONFIG_BINDING_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

#include "config/config.h"

uint32_t sweets_modifier_from_name(const char *name);

const char *sweets_modifier_name(uint32_t modifier);

bool sweets_binding_parse(const char *spec, uint32_t mod_key,
	uint32_t *modifiers_out, xkb_keysym_t *keysym_out);

bool sweets_binding_parse_sequence(const char *spec, uint32_t mod_key,
	struct sweets_key_combo **sequence_out, size_t *sequence_length_out);

enum sweets_action sweets_action_from_name(const char *name);

bool sweets_switch_binding_parse(
	const char *spec, enum sweets_switch_type *type_out, bool *enabled_out);

#endif
