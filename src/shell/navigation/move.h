#ifndef SWEETS_MOVE_H
#define SWEETS_MOVE_H

struct sweets_compositor;
struct sweets_view;

struct sweets_view *sweets_view_move_direction(
	struct sweets_compositor *compositor, int dx, int dy);

struct sweets_view *sweets_view_eject_move_direction(
	struct sweets_compositor *compositor, int dx, int dy);

#endif
