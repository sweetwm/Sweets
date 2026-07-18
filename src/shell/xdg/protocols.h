#ifndef SWEETS_XDG_PROTOCOLS_H
#define SWEETS_XDG_PROTOCOLS_H

#include <stdbool.h>

struct sweets_compositor;

// --- activation ---

bool sweets_xdg_activation_init(struct sweets_compositor *compositor);
void sweets_xdg_activation_finish(struct sweets_compositor *compositor);

// --- foreign toplevel management ---

bool sweets_xdg_foreign_init(struct sweets_compositor *compositor);
void sweets_xdg_foreign_finish(struct sweets_compositor *compositor);

// --- shell ---

bool sweets_xdg_shell_init(struct sweets_compositor *compositor);
void sweets_xdg_shell_finish(struct sweets_compositor *compositor);

// --- toplevel icons ---

bool sweets_xdg_toplevel_icon_init(struct sweets_compositor *compositor);
void sweets_xdg_toplevel_icon_finish(struct sweets_compositor *compositor);

#endif
