#ifndef SWEETS_XDG_TOPLEVEL_ICON_H
#define SWEETS_XDG_TOPLEVEL_ICON_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_xdg_toplevel_icon_init(struct sweets_compositor *compositor);
void sweets_xdg_toplevel_icon_finish(struct sweets_compositor *compositor);

#endif
