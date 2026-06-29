#ifndef SWEETS_POINTER_CONSTRAINTS_H
#define SWEETS_POINTER_CONSTRAINTS_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_compositor;
struct sweets_seat;
struct wlr_pointer;

bool sweets_pointer_constraints_init(struct sweets_compositor *compositor);
void sweets_pointer_constraints_finish(struct sweets_compositor *compositor);
void sweets_pointer_constraints_update_focus(struct sweets_seat *seat);
bool sweets_pointer_constraints_motion(struct sweets_seat *seat,
	struct wlr_pointer *pointer, uint32_t time_msec, double *dx, double *dy,
	double dx_unaccel, double dy_unaccel);
bool sweets_pointer_constraints_absolute(struct sweets_seat *seat,
	struct wlr_pointer *pointer, double *lx, double *ly);

#endif
