#ifndef SWEETS_KEYBINDINGS_H
#define SWEETS_KEYBINDINGS_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

struct sweets_server;

// Match a pressed keysym + modifier mask against the configured bindings and
// run the matching action. Returns true if a binding consumed the key (so it
// must not be forwarded to the client)
bool sweets_keybinding_dispatch(
	struct sweets_server *server, xkb_keysym_t sym, uint32_t modifiers);

#endif
