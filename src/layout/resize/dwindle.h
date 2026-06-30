#ifndef SWEETS_LAYOUT_DWINDLE_RESIZE_H
#define SWEETS_LAYOUT_DWINDLE_RESIZE_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_view;

bool sweets_layout_dwindle_drag_start(struct sweets_view *view, uint32_t edges,
	double *vertical_ratio, double *horizontal_ratio);

void sweets_layout_resize_dwindle(struct sweets_view *view, uint32_t edges,
	double start_vertical, double start_horizontal, int dx, int dy);

#endif
