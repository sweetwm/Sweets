#ifndef SWEETS_FOCUS_H
#define SWEETS_FOCUS_H

struct sweets_compositor;
struct sweets_view;

// Focus the nearest tiled neighbor in a direction
struct sweets_view *sweets_view_focus_direction(
	struct sweets_compositor *compositor, int dx, int dy);

#endif
