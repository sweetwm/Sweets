#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/util/edges.h>

#include "compositor.h"
#include "config/config.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/layout.h"
#include "layout/resize.h"
#include "scene/border.h"
#include "shell/resize_transaction.h"
#include "shell/view.h"

#define SWEETS_MIN_WINDOW_SIZE 32

// Current outer box of a view in layout coordinates
static struct wlr_box view_box(struct sweets_view *view) {
	struct wlr_box geo = sweets_view_geometry(view);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = geo.width,
		.height = geo.height,
	};
}

static const char *resize_cursor_name(uint32_t edges) {
	switch (edges) {
	case WLR_EDGE_TOP:
		return "n-resize";
	case WLR_EDGE_BOTTOM:
		return "s-resize";
	case WLR_EDGE_LEFT:
		return "w-resize";
	case WLR_EDGE_RIGHT:
		return "e-resize";
	case WLR_EDGE_TOP | WLR_EDGE_LEFT:
		return "nw-resize";
	case WLR_EDGE_TOP | WLR_EDGE_RIGHT:
		return "ne-resize";
	case WLR_EDGE_BOTTOM | WLR_EDGE_LEFT:
		return "sw-resize";
	default:
		return "se-resize";
	}
}

void sweets_grab_begin_move(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (view == NULL || seat->grab.mode != SWEETS_GRAB_NONE) {
		return;
	}
	sweets_view_focus(view);
	struct wlr_box box = view_box(view);
	// Tiled windows drag freely, then drop into the slot under the cursor
	// (reorder, re-home across monitors); floating keep the dropped
	// position but still re-home membership to the drop monitor
	wlr_scene_node_raise_to_top(&view->scene_tree->node);

	seat->grab.mode = SWEETS_GRAB_MOVE;
	seat->grab.view = view;
	seat->grab.start_x = seat->cursor->x;
	seat->grab.start_y = seat->cursor->y;
	seat->grab.start_box = box;
	seat->grab.edges = WLR_EDGE_NONE;

	// Move anchor: by default recenter the window under the cursor on grab
	int border = sweets_border_width(view);
	if (seat->compositor->config->drag_center_cursor && !view->floating) {
		seat->grab.move_offset_x = -(box.width + 2 * border) / 2.0;
		seat->grab.move_offset_y = -(box.height + 2 * border) / 2.0;
	} else {
		seat->grab.move_offset_x = box.x - seat->cursor->x;
		seat->grab.move_offset_y = box.y - seat->cursor->y;
	}
	wlr_cursor_set_xcursor(seat->cursor, seat->xcursor_manager, "grabbing");

	if (!view->floating) {
		sweets_layout_arrange(seat->compositor);
	}

	// Apply the anchor now so the window jumps on grab, before any motion
	wlr_scene_node_set_position(&view->scene_tree->node,
		(int)(seat->cursor->x + seat->grab.move_offset_x),
		(int)(seat->cursor->y + seat->grab.move_offset_y));
}

void sweets_grab_begin_resize(
	struct sweets_seat *seat, struct sweets_view *view, uint32_t edges) {
	if (view == NULL || seat->grab.mode != SWEETS_GRAB_NONE) {
		return;
	}
	sweets_view_focus(view);
	struct wlr_box box = view_box(view);

	// No edges from the caller (a MOD+drag)
	if (edges == WLR_EDGE_NONE) {
		edges = seat->cursor->x < box.x + box.width / 2.0
				? WLR_EDGE_LEFT
				: WLR_EDGE_RIGHT;
		edges |= seat->cursor->y < box.y + box.height / 2.0
				 ? WLR_EDGE_TOP
				 : WLR_EDGE_BOTTOM;
	}
	if (!sweets_resize_transaction_begin(view)) {
		return;
	}

	seat->grab.mode = SWEETS_GRAB_RESIZE;
	seat->grab.view = view;
	seat->grab.start_x = seat->cursor->x;
	seat->grab.start_y = seat->cursor->y;
	seat->grab.start_box = box;
	seat->grab.edges = edges;
	seat->grab.start_master = sweets_layout_master_percent(view);
	seat->grab.start_weight = view->stack_weight;
	struct sweets_view *neighbor =
		sweets_layout_stack_neighbor(view, edges);
	seat->grab.start_weight_other =
		neighbor != NULL ? neighbor->stack_weight : 0.0;
	wlr_cursor_set_xcursor(
		seat->cursor, seat->xcursor_manager, resize_cursor_name(edges));
}

bool sweets_grab_process_motion(struct sweets_seat *seat, uint32_t time) {
	struct sweets_view *view = seat->grab.view;
	if (seat->grab.mode == SWEETS_GRAB_NONE || view == NULL) {
		return false;
	}

	int dx = (int)(seat->cursor->x - seat->grab.start_x);
	int dy = (int)(seat->cursor->y - seat->grab.start_y);

	if (seat->grab.mode == SWEETS_GRAB_MOVE) {
		// Hold the grab anchor (centered or preserved) under the cursor
		wlr_scene_node_set_position(&view->scene_tree->node,
			(int)(seat->cursor->x + seat->grab.move_offset_x),
			(int)(seat->cursor->y + seat->grab.move_offset_y));
	} else if (view->floating) {
		struct wlr_box box = sweets_resize_box(seat->grab.start_box,
			seat->grab.edges, dx, dy, SWEETS_MIN_WINDOW_SIZE);
		wlr_scene_node_set_position(
			&view->scene_tree->node, box.x, box.y);
		// xwayland needs the content origin; xdg ignores x/y
		int border = sweets_border_width(view);
		sweets_view_configure(
			view, (struct wlr_box){.x = box.x + border,
				      .y = box.y + border,
				      .width = box.width,
				      .height = box.height});
	} else if (seat->compositor->resize_workspace != view->workspace) {
		// Consume until release after lifecycle cancellation
		return true;
	} else {
		// Tiled resize adjusts the split and stack weights
		sweets_layout_resize_split(
			view, seat->grab.edges, seat->grab.start_master, dx);
		sweets_layout_resize_stack(view, seat->grab.edges,
			seat->grab.start_weight, seat->grab.start_weight_other,
			dy);
	}
	return true;
}

void sweets_grab_end(struct sweets_seat *seat) {
	// Drop moved tiled windows into the target slot
	struct sweets_view *view = seat->grab.view;
	bool resizing = seat->grab.mode == SWEETS_GRAB_RESIZE && view != NULL;
	bool moving = seat->grab.mode == SWEETS_GRAB_MOVE && view != NULL;
	bool tiled_move = moving && !view->floating;
	bool floating_move = moving && view->floating;
	double drop_x = seat->cursor->x;
	double drop_y = seat->cursor->y;
	// Pre-drag center: the side the window came from sets the entry edge
	double origin_x =
		seat->grab.start_box.x + seat->grab.start_box.width / 2.0;
	double origin_y =
		seat->grab.start_box.y + seat->grab.start_box.height / 2.0;

	seat->grab.mode = SWEETS_GRAB_NONE;
	seat->grab.view = NULL;
	seat->grab.edges = WLR_EDGE_NONE;

	if (resizing) {
		sweets_resize_transaction_end(view);
	}
	if (tiled_move) {
		sweets_layout_drop_view(
			view, drop_x, drop_y, origin_x, origin_y);
	} else if (floating_move) {
		sweets_layout_rehome_floating(view, drop_x, drop_y);
	}
}

void sweets_grab_cancel_view(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (seat->grab.view == view) {
		if (seat->grab.mode == SWEETS_GRAB_RESIZE) {
			sweets_resize_transaction_cancel(seat->compositor);
		}
		sweets_grab_end(seat);
	}
}
