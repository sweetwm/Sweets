#ifndef SWEETS_FULLSCREEN_H
#define SWEETS_FULLSCREEN_H

#include <stdbool.h>

struct sweets_view;

// Enter or leave fullscreen on a mapped view, no-op when already in the state
void sweets_view_set_fullscreen(struct sweets_view *view, bool fullscreen);

// Flip the view's fullscreen state
void sweets_view_toggle_fullscreen(struct sweets_view *view);

#endif
