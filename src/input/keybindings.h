#ifndef SWEETS_KEYBINDINGS_H
#define SWEETS_KEYBINDINGS_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

struct sweets_compositor;

// Dispatch the matching keybinding action
bool sweets_keybinding_dispatch(struct sweets_compositor *compositor,
	xkb_keysym_t sym, uint32_t modifiers);

#endif
