#ifndef SWEETS_XDG_ACTIVATION_H
#define SWEETS_XDG_ACTIVATION_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_xdg_activation_init(struct sweets_compositor *compositor);
void sweets_xdg_activation_finish(struct sweets_compositor *compositor);

#endif
