#ifndef SWEETS_LAYOUT_GRID_RESIZE_H
#define SWEETS_LAYOUT_GRID_RESIZE_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_view;

bool sweets_layout_grid_drag_start(struct sweets_view *view, uint32_t edges,
	double *col_self, double *col_other, double *row_self,
	double *row_other);

void sweets_layout_resize_grid(struct sweets_view *view, uint32_t edges,
	double start_col_self, double start_col_other, double start_row_self,
	double start_row_other, int dx, int dy);

bool sweets_layout_resize_grid_keyboard(
	struct sweets_view *view, bool vertical, bool grow);

#endif
