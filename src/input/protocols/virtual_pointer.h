#ifndef SWEETS_VIRTUAL_POINTER_H
#define SWEETS_VIRTUAL_POINTER_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_virtual_pointer_init(struct sweets_compositor *compositor);
void sweets_virtual_pointer_finish(struct sweets_compositor *compositor);

#endif
