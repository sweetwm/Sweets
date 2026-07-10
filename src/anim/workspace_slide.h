#ifndef SWEETS_ANIM_WORKSPACE_SLIDE_H
#define SWEETS_ANIM_WORKSPACE_SLIDE_H

#include <stdbool.h>
#include <time.h>

struct sweets_output;
struct sweets_view;

struct sweets_ws_slide {
	bool active;
	bool vertical;	    // slide axis: false = horizontal, true = vertical
	int old_index;	    // workspace sliding out
	int new_index;	    // workspace sliding in
	int dir;	    // +1: new enters from right/bottom, -1: left/top
	double distance;    // travel in layout px (output width or height)
	double duration_ms; // total slide length
	struct timespec start;
};

void sweets_ws_slide_begin(
	struct sweets_output *output, int old_index, int new_index);

bool sweets_ws_slide_tick(struct sweets_output *output);

void sweets_ws_slide_abort(struct sweets_output *output);

void sweets_ws_slide_reclip(struct sweets_view *view);

#endif
