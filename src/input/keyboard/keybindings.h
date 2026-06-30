#ifndef SWEETS_KEYBINDINGS_H
#define SWEETS_KEYBINDINGS_H

#include <stdbool.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

struct sweets_compositor;
struct sweets_seat;

// Dispatch the matching keybinding action
bool sweets_keybinding_dispatch(struct sweets_compositor *compositor,
	xkb_keysym_t sym, uint32_t modifiers);

bool sweets_keybindings_init(struct sweets_seat *seat);
void sweets_keybindings_finish(struct sweets_seat *seat);
void sweets_keybindings_reset(struct sweets_compositor *compositor);

#endif
