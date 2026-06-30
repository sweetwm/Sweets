#ifndef SWEETS_LAYOUT_TILE_RESIZE_H
#define SWEETS_LAYOUT_TILE_RESIZE_H

#include <stdint.h>

struct sweets_view;

double sweets_layout_master_percent(struct sweets_view *view);

void sweets_layout_resize_split(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy);

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dx, int dy);

#endif
