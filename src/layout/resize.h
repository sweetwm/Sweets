#ifndef SWEETS_RESIZE_H
#define SWEETS_RESIZE_H

#include <stdbool.h>
#include <stdint.h>
#include <wlr/util/box.h>

// Compute a new window box for an interactive resize
struct wlr_box sweets_resize_box(
	struct wlr_box start, uint32_t edges, int dx, int dy, int min);

// Apply one keyboard resize step to the master/stack split
double sweets_resize_master_percent(
	double percent, bool focused_master, bool grow);

// Transfer one keyboard resize step between adjacent stack windows
bool sweets_resize_stack_pair(
	double *self_weight, double *neighbor_weight, bool grow);

#endif
