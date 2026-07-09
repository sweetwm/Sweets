#ifndef SWEETS_DIRECTION_H
#define SWEETS_DIRECTION_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_view;
struct sweets_workspace;

struct sweets_view *sweets_directional_neighbor(struct sweets_workspace *ws,
	struct sweets_view *current, int dx, int dy, bool *aligned_out);

struct sweets_output *sweets_output_in_direction(
	struct sweets_compositor *compositor, struct sweets_output *from,
	int dx, int dy);

struct sweets_view *sweets_entry_target(
	struct sweets_workspace *ws, int dx, int dy);

bool sweets_is_frontier(
	struct sweets_view *view, struct sweets_workspace *ws, int dx, int dy);

#endif
