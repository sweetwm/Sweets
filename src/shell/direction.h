#ifndef SWEETS_DIRECTION_H
#define SWEETS_DIRECTION_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_view;
struct sweets_workspace;

// Shared spatial queries for directional focus and window movement
// In every call exactly one of dx/dy is non-zero

// Nearest tiled neighbor of `current` within its workspace
struct sweets_view *sweets_directional_neighbor(struct sweets_workspace *ws,
	struct sweets_view *current, int dx, int dy);

// Adjacent output in the travel direction, or NULL when there is none
struct sweets_output *sweets_output_in_direction(
	struct sweets_compositor *compositor, struct sweets_output *from,
	int dx, int dy);

// Tiled window nearest the entry edge when crossing into `ws`, NULL when empty
// Ties break toward the top/left
struct sweets_view *sweets_entry_target(
	struct sweets_workspace *ws, int dx, int dy);

// True when no other tiled view in `ws` sits closer to the entry edge
bool sweets_is_frontier(
	struct sweets_view *view, struct sweets_workspace *ws, int dx, int dy);

#endif
