#ifndef SWEETS_INPUT_PROTOCOL_GLOBALS_H
#define SWEETS_INPUT_PROTOCOL_GLOBALS_H

#include <stdbool.h>

struct sweets_compositor;

// --- selection ---

bool sweets_selection_init(struct sweets_compositor *compositor);

// --- virtual keyboard ---

bool sweets_virtual_keyboard_init(struct sweets_compositor *compositor);
void sweets_virtual_keyboard_finish(struct sweets_compositor *compositor);

// --- virtual pointer ---

bool sweets_virtual_pointer_init(struct sweets_compositor *compositor);
void sweets_virtual_pointer_finish(struct sweets_compositor *compositor);

#endif
