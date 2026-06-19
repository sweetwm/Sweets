#ifndef SWEETS_VIRTUAL_KEYBOARD_H
#define SWEETS_VIRTUAL_KEYBOARD_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_virtual_keyboard_init(struct sweets_compositor *compositor);
void sweets_virtual_keyboard_finish(struct sweets_compositor *compositor);

#endif
