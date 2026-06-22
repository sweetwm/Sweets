#ifndef SWEETS_XDG_FOREIGN_H
#define SWEETS_XDG_FOREIGN_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_xdg_foreign_init(struct sweets_compositor *compositor);
void sweets_xdg_foreign_finish(struct sweets_compositor *compositor);

#endif
