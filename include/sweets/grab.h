#ifndef SWEETS_GRAB_H
#define SWEETS_GRAB_H

#include <stdint.h>
#include <wlr/util/box.h>

struct sweets_seat;
struct sweets_view;

enum sweets_grab_mode {
	SWEETS_GRAB_NONE,
	SWEETS_GRAB_MOVE,
	SWEETS_GRAB_RESIZE,
};

// Interactive pointer grab state: drag-to-move and drag-to-resize a floating
// view. One grab at a time; embedded by value in the seat.
struct sweets_grab {
	enum sweets_grab_mode mode;
	struct sweets_view *view; // grabbed view; NULL when mode is NONE
	double start_x, start_y;  // cursor layout coords at grab start
	struct wlr_box start_box; // view geometry at grab start
	uint32_t edges;		  // wlr_edges mask, RESIZE only
};

// Begin an interactive move/resize, anchored to the current cursor position.
// Floats the view in place if it is tiled. No-op if view is NULL or a grab is
// already active. For resize, pass WLR_EDGE_NONE to pick edges from the cursor
// quadrant, or a concrete edge mask from a client request_resize.
void sweets_grab_begin_move(struct sweets_seat *seat, struct sweets_view *view);
void sweets_grab_begin_resize(
	struct sweets_seat *seat, struct sweets_view *view, uint32_t edges);

// Apply the current cursor position to the active grab. Returns true when a
// grab consumed the motion, false when idle.
bool sweets_grab_process_motion(struct sweets_seat *seat, uint32_t time);

// End the active grab (pointer release). No-op when idle.
void sweets_grab_end(struct sweets_seat *seat);

// Cancel the grab if it targets `view` (the view is unmapping or destroying).
void sweets_grab_cancel_view(
	struct sweets_seat *seat, struct sweets_view *view);

#endif
