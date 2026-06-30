#include "input/protocols/pointer_constraints.h"

#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_pointer_constraints_v1.h>
#include <wlr/types/wlr_relative_pointer_v1.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>
#include <wlr/util/region.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "shell/view/view.h"

struct sweets_pointer_constraint {
	struct wl_list link; // sweets_seat.pointer_constraints
	struct sweets_seat *seat;
	struct wlr_pointer_constraint_v1 *constraint;
	struct wl_listener destroy;
};

static struct wlr_surface *focused_root_surface(struct sweets_seat *seat) {
	struct wlr_surface *surface =
		seat->wlr_seat->pointer_state.focused_surface;
	return surface != NULL ? wlr_surface_get_root_surface(surface) : NULL;
}

static bool constraint_applies(
	struct sweets_seat *seat, struct wlr_pointer *pointer) {
	struct wlr_pointer_constraint_v1 *constraint =
		seat->active_pointer_constraint;
	if (constraint == NULL ||
		pointer->base.type != WLR_INPUT_DEVICE_POINTER) {
		return false;
	}
	return constraint->surface == focused_root_surface(seat);
}

static bool constraint_surface_origin(
	struct sweets_seat *seat, double *lx, double *ly) {
	struct wlr_pointer_constraint_v1 *constraint =
		seat->active_pointer_constraint;
	if (constraint == NULL || constraint->surface == NULL) {
		return false;
	}
	struct sweets_view *view =
		sweets_view_from_surface(seat->compositor, constraint->surface);
	if (view == NULL || view->surface_tree == NULL) {
		return false;
	}
	int ix, iy;
	if (!wlr_scene_node_coords(&view->surface_tree->node, &ix, &iy)) {
		return false;
	}
	*lx = ix;
	*ly = iy;
	return true;
}

static void warp_to_cursor_hint(struct sweets_seat *seat,
	struct wlr_pointer_constraint_v1 *constraint) {
	if (constraint == NULL ||
		!(constraint->current.committed &
			WLR_POINTER_CONSTRAINT_V1_STATE_CURSOR_HINT)) {
		return;
	}

	double lx, ly;
	if (!constraint_surface_origin(seat, &lx, &ly)) {
		return;
	}
	double sx = constraint->current.cursor_hint.x;
	double sy = constraint->current.cursor_hint.y;
	wlr_cursor_warp(seat->cursor, NULL, lx + sx, ly + sy);
	wlr_seat_pointer_warp(seat->wlr_seat, sx, sy);
}

static void constrain_cursor(struct sweets_seat *seat,
	struct wlr_pointer_constraint_v1 *constraint) {
	if (seat->active_pointer_constraint == constraint) {
		return;
	}
	if (seat->active_pointer_constraint != NULL) {
		if (constraint == NULL) {
			warp_to_cursor_hint(
				seat, seat->active_pointer_constraint);
		}
		wlr_pointer_constraint_v1_send_deactivated(
			seat->active_pointer_constraint);
	}

	seat->active_pointer_constraint = constraint;
	if (constraint != NULL) {
		wlr_pointer_constraint_v1_send_activated(constraint);
	}
}

static void constraint_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_pointer_constraint *constraint =
		wl_container_of(listener, constraint, destroy);
	struct sweets_seat *seat = constraint->seat;

	if (seat->active_pointer_constraint == constraint->constraint) {
		warp_to_cursor_hint(seat, constraint->constraint);
		seat->active_pointer_constraint = NULL;
	}

	wl_list_remove(&constraint->destroy.link);
	wl_list_remove(&constraint->link);
	free(constraint);
}

static void manager_handle_new_constraint(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor = wl_container_of(
		listener, compositor, pointer_constraints_new_constraint);
	struct wlr_pointer_constraint_v1 *wlr_constraint = data;
	struct sweets_seat *seat = compositor->seat;
	if (seat == NULL || wlr_constraint->seat != seat->wlr_seat) {
		return;
	}

	struct sweets_pointer_constraint *constraint =
		calloc(1, sizeof(*constraint));
	if (constraint == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate pointer constraint");
		return;
	}
	constraint->seat = seat;
	constraint->constraint = wlr_constraint;
	constraint->destroy.notify = constraint_handle_destroy;
	wl_signal_add(&wlr_constraint->events.destroy, &constraint->destroy);
	wl_list_insert(&seat->pointer_constraints, &constraint->link);

	if (wlr_constraint->surface == focused_root_surface(seat)) {
		constrain_cursor(seat, wlr_constraint);
	}
}

static void manager_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor = wl_container_of(
		listener, compositor, pointer_constraints_destroy);

	wl_list_remove(&compositor->pointer_constraints_new_constraint.link);
	wl_list_remove(&compositor->pointer_constraints_destroy.link);
	compositor->pointer_constraints = NULL;
}

bool sweets_pointer_constraints_init(struct sweets_compositor *compositor) {
	compositor->relative_pointer_manager =
		wlr_relative_pointer_manager_v1_create(compositor->wl_display);
	if (compositor->relative_pointer_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create relative-pointer manager");
		return false;
	}

	compositor->pointer_constraints =
		wlr_pointer_constraints_v1_create(compositor->wl_display);
	if (compositor->pointer_constraints == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create pointer-constraints manager");
		return false;
	}
	compositor->pointer_constraints_new_constraint.notify =
		manager_handle_new_constraint;
	wl_signal_add(&compositor->pointer_constraints->events.new_constraint,
		&compositor->pointer_constraints_new_constraint);
	compositor->pointer_constraints_destroy.notify = manager_handle_destroy;
	wl_signal_add(&compositor->pointer_constraints->events.destroy,
		&compositor->pointer_constraints_destroy);
	return true;
}

void sweets_pointer_constraints_finish(struct sweets_compositor *compositor) {
	if (compositor->seat != NULL) {
		struct sweets_pointer_constraint *constraint, *tmp;
		wl_list_for_each_safe (constraint, tmp,
			&compositor->seat->pointer_constraints, link) {
			if (compositor->seat->active_pointer_constraint ==
				constraint->constraint) {
				wlr_pointer_constraint_v1_send_deactivated(
					constraint->constraint);
				compositor->seat->active_pointer_constraint =
					NULL;
			}
			wl_list_remove(&constraint->destroy.link);
			wl_list_remove(&constraint->link);
			free(constraint);
		}
	}

	if (compositor->pointer_constraints != NULL) {
		wl_list_remove(
			&compositor->pointer_constraints_new_constraint.link);
		wl_list_remove(&compositor->pointer_constraints_destroy.link);
		compositor->pointer_constraints = NULL;
	}
	compositor->relative_pointer_manager = NULL;
}

void sweets_pointer_constraints_update_focus(struct sweets_seat *seat) {
	if (seat == NULL || seat->compositor->pointer_constraints == NULL) {
		return;
	}
	struct wlr_surface *surface = focused_root_surface(seat);
	struct wlr_pointer_constraint_v1 *constraint =
		surface != NULL
			? wlr_pointer_constraints_v1_constraint_for_surface(
				  seat->compositor->pointer_constraints,
				  surface, seat->wlr_seat)
			: NULL;
	constrain_cursor(seat, constraint);
}

static bool apply_confine(struct sweets_seat *seat, double *dx, double *dy) {
	struct wlr_pointer_constraint_v1 *constraint =
		seat->active_pointer_constraint;
	if (constraint == NULL ||
		constraint->type != WLR_POINTER_CONSTRAINT_V1_CONFINED) {
		return false;
	}

	double lx, ly;
	if (!constraint_surface_origin(seat, &lx, &ly)) {
		return false;
	}
	double sx = seat->cursor->x - lx;
	double sy = seat->cursor->y - ly;
	double confined_sx, confined_sy;
	if (!wlr_region_confine(&constraint->region, sx, sy, sx + *dx, sy + *dy,
		    &confined_sx, &confined_sy)) {
		return false;
	}
	*dx = confined_sx - sx;
	*dy = confined_sy - sy;
	return true;
}

bool sweets_pointer_constraints_motion(struct sweets_seat *seat,
	struct wlr_pointer *pointer, uint32_t time_msec, double *dx, double *dy,
	double dx_unaccel, double dy_unaccel) {
	if (seat->compositor->relative_pointer_manager != NULL) {
		wlr_relative_pointer_manager_v1_send_relative_motion(
			seat->compositor->relative_pointer_manager,
			seat->wlr_seat, (uint64_t)time_msec * 1000, *dx, *dy,
			dx_unaccel, dy_unaccel);
	}
	if (!constraint_applies(seat, pointer)) {
		return false;
	}
	if (seat->active_pointer_constraint->type ==
		WLR_POINTER_CONSTRAINT_V1_LOCKED) {
		return true;
	}
	apply_confine(seat, dx, dy);
	return false;
}

bool sweets_pointer_constraints_absolute(struct sweets_seat *seat,
	struct wlr_pointer *pointer, double *lx, double *ly) {
	if (!constraint_applies(seat, pointer)) {
		return false;
	}
	if (seat->active_pointer_constraint->type ==
		WLR_POINTER_CONSTRAINT_V1_LOCKED) {
		return true;
	}
	double dx = *lx - seat->cursor->x;
	double dy = *ly - seat->cursor->y;
	apply_confine(seat, &dx, &dy);
	*lx = seat->cursor->x + dx;
	*ly = seat->cursor->y + dy;
	return false;
}
