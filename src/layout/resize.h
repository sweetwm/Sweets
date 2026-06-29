#ifndef SWEETS_RESIZE_H
#define SWEETS_RESIZE_H

#include <stdbool.h>
#include <stdint.h>
#include <wlr/util/box.h>

struct wlr_box sweets_resize_box(
	struct wlr_box start, uint32_t edges, int dx, int dy, int min);

double sweets_resize_master_percent(
	double percent, bool focused_master, bool grow);

bool sweets_resize_stack_pair(
	double *self_weight, double *neighbor_weight, bool grow);

int sweets_resize_split_delta(bool horizontal, bool master_low, int dx, int dy);

int sweets_resize_stack_delta(bool stack_horizontal, int dx, int dy);

struct sweets_dwindle_drag {
	bool master;	      // master (1st split) ratio changed
	double master_pct;    // new master %, valid iff master
	bool secondary;	      // secondary (2nd split) ratio changed
	double secondary_pct; // new secondary %, valid iff secondary
};

struct sweets_dwindle_drag sweets_resize_dwindle(int idx, int count,
	uint32_t edges, double start_master, double start_secondary, int dx,
	int dy, int width_span, int height_span);

#endif
