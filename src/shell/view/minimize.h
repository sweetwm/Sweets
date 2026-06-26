#ifndef SWEETS_VIEW_MINIMIZE_H
#define SWEETS_VIEW_MINIMIZE_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;

void sweets_view_set_minimized(struct sweets_view *view, bool minimized);

bool sweets_view_restore_last_minimized(struct sweets_compositor *compositor);

#endif
