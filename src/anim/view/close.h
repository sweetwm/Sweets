#ifndef SWEETS_ANIM_WINDOW_CLOSE_H
#define SWEETS_ANIM_WINDOW_CLOSE_H

#include <stdbool.h>
#include <time.h>

#include "anim/bezier.h"

struct sweets_config;
struct wlr_scene_tree;

// Per-snapshot fade state; config is captured at begin, never on the frame path
struct sweets_close_fade {
	bool active;
	struct timespec start;
	int duration_ms;
	struct sweets_bezier curve;
};

// Arm a fade on a detached close snapshot; no-op when the effect is disabled
void sweets_anim_close_begin(
	struct sweets_close_fade *fade, const struct sweets_config *config);

// Apply the eased opacity for this frame; false once the fade has finished
bool sweets_anim_close_tick(
	struct sweets_close_fade *fade, struct wlr_scene_tree *snapshot);

#endif
