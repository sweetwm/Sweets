#ifndef SWEETS_KEYBINDINGS_H
#define SWEETS_KEYBINDINGS_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

struct sweets_server;

// Run the action bound to this keysym+modifiers. True if a binding consumed it
bool sweets_keybinding_dispatch(
	struct sweets_server *server, xkb_keysym_t sym, uint32_t modifiers);

#endif
