#ifndef SWEETS_SHORTCUTS_INHIBIT_H
#define SWEETS_SHORTCUTS_INHIBIT_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_seat;

bool sweets_shortcuts_inhibit_init(struct sweets_compositor *compositor);
void sweets_shortcuts_inhibit_finish(struct sweets_compositor *compositor);
bool sweets_shortcuts_inhibited(struct sweets_seat *seat);

#endif
