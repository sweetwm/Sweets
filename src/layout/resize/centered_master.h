#ifndef SWEETS_LAYOUT_CENTERED_MASTER_RESIZE_H
#define SWEETS_LAYOUT_CENTERED_MASTER_RESIZE_H

#include <stdint.h>

struct sweets_view;

void sweets_layout_resize_centered(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy);

struct sweets_view *sweets_layout_centered_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_centered_stack(struct sweets_view *view,
	uint32_t edges, double start_self, double start_other, int dx, int dy);

#endif
