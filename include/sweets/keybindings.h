#ifndef SWEETS_KEYBINDINGS_H
#define SWEETS_KEYBINDINGS_H

#include <stdbool.h>
#include <xkbcommon/xkbcommon.h>

struct sweets_server;

// Temporary hard-coded keybindings
bool sweets_keybinding_handle(struct sweets_server *server, xkb_keysym_t sym);

#endif
