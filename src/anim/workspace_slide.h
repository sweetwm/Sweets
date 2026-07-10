#ifndef SWEETS_ANIM_WORKSPACE_SLIDE_H
#define SWEETS_ANIM_WORKSPACE_SLIDE_H

#include <stdbool.h>
#include <time.h>

struct sweets_output;

struct sweets_ws_slide {
	bool active;
	int old_index;	    // workspace sliding out
	int new_index;	    // workspace sliding in
	int dir;	    // +1: new enters from the right, -1: from the left
	double distance;    // horizontal travel in layout px (output width)
	double duration_ms; // total slide length
	struct timespec start;
};

void sweets_ws_slide_begin(
	struct sweets_output *output, int old_index, int new_index);

bool sweets_ws_slide_tick(struct sweets_output *output);

void sweets_ws_slide_abort(struct sweets_output *output);

#endif
