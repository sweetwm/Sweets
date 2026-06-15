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

// Interactive pointer grab state. One grab at a time; lives by value in seat
struct sweets_grab {
	enum sweets_grab_mode mode;
	struct sweets_view *view;  // grabbed view; NULL when mode is NONE
	double start_x, start_y;   // cursor layout coords at grab start
	struct wlr_box start_box;  // view geometry at grab start
	uint32_t edges;		   // wlr_edges mask, RESIZE only
	double start_master;	   // master % at grab start, tiled RESIZE only
	double start_weight;	   // grabbed view's stack weight at grab start
	double start_weight_other; // its stack neighbor's weight at grab start
};

// Begin an interactive move/resize at the cursor. No-op if view is NULL or a
// grab is active. For resize, WLR_EDGE_NONE picks edges from the cursor
// quadrant
void sweets_grab_begin_move(struct sweets_seat *seat, struct sweets_view *view);
void sweets_grab_begin_resize(
	struct sweets_seat *seat, struct sweets_view *view, uint32_t edges);

// Apply the cursor position to the active grab. True if it consumed the motion
bool sweets_grab_process_motion(struct sweets_seat *seat, uint32_t time);

// End the active grab (pointer release). No-op when idle.
void sweets_grab_end(struct sweets_seat *seat);

// Cancel the grab if it targets `view` (the view is unmapping or destroying).
void sweets_grab_cancel_view(
	struct sweets_seat *seat, struct sweets_view *view);

#endif
