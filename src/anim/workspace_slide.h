#ifndef SWEETS_ANIM_WORKSPACE_SLIDE_H
#define SWEETS_ANIM_WORKSPACE_SLIDE_H

#include <stdbool.h>
#include <time.h>

#include "anim/bezier.h"

struct sweets_output;
struct sweets_view;

struct sweets_ws_slide {
	bool active;
	bool vertical; // slide axis: false = horizontal, true = vertical
	bool out_bars_masked;
	bool in_bars_masked;
	int out_index;	 // workspace leaving; hidden when the slide settles
	int in_index;	 // workspace arriving; visible when the slide settles
	double out_from; // leaving-ws axis offset at t=0
	double out_to;	 // leaving-ws axis offset at t=1
	double in_from;	 // arriving-ws axis offset at t=0
	double in_to;	 // arriving-ws axis offset at t=1 (0 = resting slot)
	double distance; // output size along the slide axis (px)
	double duration_ms;	    // total slide length
	struct sweets_bezier curve; // easing curve, captured at begin
	struct timespec start;
};

void sweets_ws_slide_begin(
	struct sweets_output *output, int old_index, int new_index);

bool sweets_ws_slide_tick(struct sweets_output *output);

// Restore current slide positions after a layout transaction lands geometry
void sweets_ws_slide_reapply(struct sweets_output *output);

void sweets_ws_slide_abort(struct sweets_output *output);

// Settle before changing scene ownership, geometry, or visibility
void sweets_ws_slide_prepare_mutation(struct sweets_output *output);

void sweets_ws_slide_prepare_view_mutation(struct sweets_view *view);

void sweets_ws_slide_reclip(struct sweets_view *view);

#endif
