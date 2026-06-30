#ifndef SWEETS_GRAB_H
#define SWEETS_GRAB_H

#include <stdint.h>
#include <wlr/util/box.h>

struct sweets_seat;
struct sweets_view;
struct sweets_compositor;

enum sweets_grab_mode {
	SWEETS_GRAB_NONE,
	SWEETS_GRAB_MOVE,
	SWEETS_GRAB_RESIZE,
};

// Interactive pointer grab state, stored by value in seat
struct sweets_grab {
	enum sweets_grab_mode mode;
	struct sweets_view *view;  // grabbed view; NULL when mode is NONE
	double start_x, start_y;   // cursor layout coords at grab start
	struct wlr_box start_box;  // view geometry at grab start
	double move_offset_x;	   // window top-left minus cursor, MOVE only
	double move_offset_y;	   // (centered grab or preserved grab point)
	uint32_t edges;		   // wlr_edges mask, RESIZE only
	double start_master;	   // master % at grab start, tiled RESIZE only
	double start_secondary;	   // dwindle 2nd-split % at grab start, RESIZE
				   // only
	double start_weight;	   // grabbed view's stack weight at grab start
	double start_weight_other; // its stack neighbor's weight at grab start
};

// Begin an interactive move/resize at the cursor
// WLR_EDGE_NONE picks resize edges from the cursor quadrant
void sweets_grab_begin_move(struct sweets_seat *seat, struct sweets_view *view);
void sweets_grab_begin_resize(
	struct sweets_seat *seat, struct sweets_view *view, uint32_t edges);

// Apply cursor position to the active grab
bool sweets_grab_process_motion(struct sweets_seat *seat, uint32_t time);

// End the active grab on pointer release
void sweets_grab_end(struct sweets_seat *seat);

// Cancel the grab if it targets `view`
void sweets_grab_cancel_view(
	struct sweets_seat *seat, struct sweets_view *view);

// Abort an in-flight interactive resize when a layout change disrupts it
// (workspace switch, output removal, a view leaving). No-op if not resizing
void sweets_resize_grab_abort(struct sweets_compositor *compositor);

#endif
