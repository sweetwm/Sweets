#ifndef SWEETS_FOREIGN_TOPLEVEL_H
#define SWEETS_FOREIGN_TOPLEVEL_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;

bool sweets_foreign_toplevel_init(struct sweets_compositor *compositor);

void sweets_foreign_toplevel_finish(struct sweets_compositor *compositor);

bool sweets_foreign_toplevel_create(struct sweets_view *view);

void sweets_foreign_toplevel_destroy(struct sweets_view *view);

void sweets_foreign_toplevel_update_outputs(struct sweets_view *view);

void sweets_foreign_toplevel_update_state(struct sweets_view *view);

#endif
