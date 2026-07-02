#ifndef SWEETS_LAYOUT_COLUMNS_RESIZE_H
#define SWEETS_LAYOUT_COLUMNS_RESIZE_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_view;

struct sweets_view *sweets_layout_columns_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_columns(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dx, int dy);

bool sweets_layout_resize_columns_keyboard(
	struct sweets_view *view, bool vertical, bool grow);

#endif
