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

int sweets_resize_centered_delta(
	bool is_master, bool right_column, int count, uint32_t edges, int dx);

int sweets_resize_centered_stack_neighbor(int idx, int count, uint32_t edges);

struct sweets_dwindle_targets {
	int vertical;
	int horizontal;
};

struct sweets_dwindle_targets sweets_dwindle_drag_targets(
	int idx, int count, uint32_t edges);

int sweets_dwindle_split_span(int area_w, int area_h, int outer, int inner,
	const double *ratios, int splits, int split);

struct sweets_dwindle_kbd_target {
	int split;
	bool grow_raises;
};
struct sweets_dwindle_kbd_target sweets_dwindle_kbd_target(
	int idx, int count, bool vertical_resize);

void sweets_resize_grid_dims(int count, int *cols, int *rows);

int sweets_resize_grid_row_items(int row, int cols, int rows, int count);

int sweets_resize_grid_col_neighbor(
	int idx, int count, uint32_t edges, int *sign);

int sweets_resize_grid_row_neighbor(
	int idx, int count, uint32_t edges, int *sign);

bool sweets_resize_grid_pair(double pixels, int sign, int span, double total,
	double start_self, double start_other, double min, double *self_out,
	double *other_out);

#endif
