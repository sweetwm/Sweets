#ifndef SWEETS_ANIM_WINDOW_OPEN_H
#define SWEETS_ANIM_WINDOW_OPEN_H

#include <stdbool.h>

struct sweets_view;
struct sweets_output;

// Start the configured effect on a view's first reveal
void sweets_anim_open_begin(struct sweets_view *view);

// Reveal a formerly occluded view behind a moving layout edge
bool sweets_anim_open_begin_layout_reveal(struct sweets_view *view);

// Advance every opening view on the output; true while any is still active
bool sweets_anim_open_tick(struct sweets_output *output);

// Drop a view from the open effect and restore its normal scene state
void sweets_anim_open_forget(struct sweets_view *view);

#endif
