#ifndef SWEETS_DECORATION_H
#define SWEETS_DECORATION_H

#include <stdbool.h>

struct sweets_compositor;

// Create the xdg-decoration manager and listen for new toplevel decorations
bool sweets_decoration_init(struct sweets_compositor *compositor);

void sweets_decoration_finish(struct sweets_compositor *compositor);

#endif
