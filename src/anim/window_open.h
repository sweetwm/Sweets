#ifndef SWEETS_ANIM_WINDOW_OPEN_H
#define SWEETS_ANIM_WINDOW_OPEN_H

#include <stdbool.h>

struct sweets_view;
struct sweets_output;

// True if this view is eligible to fade in (animations on, on a visible
// workspace); shared by the fade and the open backdrop
bool sweets_anim_open_should_fade(struct sweets_view *view);

// Start fading a view's content in from transparent on its first reveal
void sweets_anim_open_begin(struct sweets_view *view);

// Reveal a formerly occluded view behind a moving layout edge
bool sweets_anim_open_begin_layout_reveal(struct sweets_view *view);

// Advance every fading view on the output; true while any is still fading
bool sweets_anim_open_tick(struct sweets_output *output);

// Drop a view from the fade set and restore full content opacity (teardown)
void sweets_anim_open_forget(struct sweets_view *view);

#endif
