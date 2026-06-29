#ifndef SWEETS_LAYOUT_DWINDLE_RESIZE_H
#define SWEETS_LAYOUT_DWINDLE_RESIZE_H

#include <stdint.h>

struct sweets_view;

double sweets_layout_dwindle_secondary(struct sweets_view *view);

void sweets_layout_resize_dwindle(struct sweets_view *view, uint32_t edges,
	double start_master, double start_secondary, int dx, int dy);

#endif
