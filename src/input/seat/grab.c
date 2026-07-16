#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/edges.h>

#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/placement/drop.h"
#include "layout/resize/centered_master.h"
#include "layout/resize/columns.h"
#include "layout/resize/dwindle.h"
#include "layout/resize/grid.h"
#include "layout/resize/resize.h"
#include "layout/resize/tile.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_MIN_WINDOW_SIZE 32

bool sweets_grab_view_moving(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	struct sweets_seat *seat = compositor->seat;
	return seat != NULL && seat->grab.mode == SWEETS_GRAB_MOVE &&
	       seat->grab.view == view;
}

bool sweets_grab_resizing(struct sweets_compositor *compositor) {
	struct sweets_seat *seat = compositor->seat;
	return seat != NULL && seat->grab.mode == SWEETS_GRAB_RESIZE;
}

static void set_workspace_resizing(
	struct sweets_workspace *workspace, bool resizing) {
	if (workspace == NULL) {
		return;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->floating && view->revealed &&
			view->xdg_toplevel != NULL) {
			wlr_xdg_toplevel_set_resizing(
				view->xdg_toplevel, resizing);
		}
	}
}

static void set_view_resizing(struct sweets_view *view, bool resizing) {
	if (view->floating) {
		if (view->xdg_toplevel != NULL) {
			wlr_xdg_toplevel_set_resizing(
				view->xdg_toplevel, resizing);
		}
	} else {
		set_workspace_resizing(view->workspace, resizing);
	}
}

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

static bool drag_needs_vacated_cover(struct sweets_view *dragged) {
	struct sweets_workspace *workspace = dragged->workspace;
	if (workspace == NULL) {
		return false;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view != dragged && !view->floating && !view->minimized &&
			view->mode == SWEETS_VIEW_NORMAL) {
			return true;
		}
	}
	return false;
}

void sweets_grab_begin_move(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (view == NULL || seat->grab.mode != SWEETS_GRAB_NONE) {
		return;
	}
	sweets_ws_slide_prepare_view_mutation(view);
	sweets_view_focus(view);
	struct wlr_box box = view_box(view);

	wlr_scene_node_raise_to_top(&view->scene_tree->node);

	seat->grab.mode = SWEETS_GRAB_MOVE;
	seat->grab.view = view;
	seat->grab.start_x = seat->cursor->x;
	seat->grab.start_y = seat->cursor->y;
	seat->grab.start_box = box;
	seat->grab.edges = WLR_EDGE_NONE;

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
		struct sweets_workspace *workspace = view->workspace;
		sweets_group_drag_eject(view);
		bool cover_vacated_slot = drag_needs_vacated_cover(view);
		if (cover_vacated_slot) {
			sweets_view_snapshot_vacated_slot(
				view, workspace, false);
		}
		sweets_layout_arrange(seat->compositor);
		sweets_txn_forget_view(view);
		if (cover_vacated_slot) {
			sweets_close_snapshots_maybe_finish(
				seat->compositor, workspace);
		}
	}

	wlr_scene_node_set_position(&view->scene_tree->node,
		(int)(seat->cursor->x + seat->grab.move_offset_x),
		(int)(seat->cursor->y + seat->grab.move_offset_y));
}

void sweets_grab_begin_resize(
	struct sweets_seat *seat, struct sweets_view *view, uint32_t edges) {
	if (view == NULL || seat->grab.mode != SWEETS_GRAB_NONE) {
		return;
	}
	sweets_ws_slide_prepare_view_mutation(view);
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
	// Tiled resize needs a master/stack boundary to drag
	if (!view->floating && view->workspace == NULL) {
		return;
	}
	set_view_resizing(view, true);

	seat->grab.mode = SWEETS_GRAB_RESIZE;
	seat->grab.view = view;
	seat->grab.start_x = seat->cursor->x;
	seat->grab.start_y = seat->cursor->y;
	seat->grab.start_box = box;
	seat->grab.edges = edges;

	double g_col_self = 0.0;
	double g_col_other = 0.0;
	double g_row_self = 0.0;
	double g_row_other = 0.0;
	double start_v = 0.0;
	double start_h = 0.0;
	if (sweets_layout_grid_drag_start(view, edges, &g_col_self,
		    &g_col_other, &g_row_self, &g_row_other)) {
		seat->grab.start_master = g_row_self;
		seat->grab.start_secondary = g_row_other;
		seat->grab.start_weight = g_col_self;
		seat->grab.start_weight_other = g_col_other;
	} else {
		if (sweets_layout_dwindle_drag_start(
			    view, edges, &start_v, &start_h)) {
			seat->grab.start_master = start_v;
			seat->grab.start_secondary = start_h;
		} else {
			seat->grab.start_master =
				sweets_layout_master_percent(view);
			seat->grab.start_secondary = 0.0;
		}
		seat->grab.start_weight = view->stack_weight;
		struct sweets_view *neighbor =
			sweets_layout_stack_neighbor(view, edges);
		if (neighbor == NULL) {
			// Centered-master columns stack vertically; their
			// neighbor differs
			neighbor = sweets_layout_centered_stack_neighbor(
				view, edges);
		}
		if (neighbor == NULL) {
			// Columns share width weight across the drag
			neighbor = sweets_layout_columns_neighbor(view, edges);
		}
		seat->grab.start_weight_other =
			neighbor != NULL ? neighbor->stack_weight : 0.0;
	}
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
		sweets_border_set_content(view, box.width, box.height);
	} else {
		sweets_layout_resize_split(view, seat->grab.edges,
			seat->grab.start_master, dx, dy);
		sweets_layout_resize_stack(view, seat->grab.edges,
			seat->grab.start_weight, seat->grab.start_weight_other,
			dx, dy);
		sweets_layout_resize_dwindle(view, seat->grab.edges,
			seat->grab.start_master, seat->grab.start_secondary, dx,
			dy);
		sweets_layout_resize_centered(view, seat->grab.edges,
			seat->grab.start_master, dx, dy);
		sweets_layout_resize_centered_stack(view, seat->grab.edges,
			seat->grab.start_weight, seat->grab.start_weight_other,
			dx, dy);
		sweets_layout_resize_grid(view, seat->grab.edges,
			seat->grab.start_weight, seat->grab.start_weight_other,
			seat->grab.start_master, seat->grab.start_secondary, dx,
			dy);
		sweets_layout_resize_columns(view, seat->grab.edges,
			seat->grab.start_weight, seat->grab.start_weight_other,
			dx, dy);
	}
	return true;
}

void sweets_grab_end(struct sweets_seat *seat) {
	struct sweets_view *view = seat->grab.view;
	bool resizing = seat->grab.mode == SWEETS_GRAB_RESIZE && view != NULL;
	bool moving = seat->grab.mode == SWEETS_GRAB_MOVE && view != NULL;
	bool tiled_move = moving && !view->floating;
	bool floating_move = moving && view->floating;
	double drop_x = seat->cursor->x;
	double drop_y = seat->cursor->y;
	double origin_x =
		seat->grab.start_box.x + seat->grab.start_box.width / 2.0;
	double origin_y =
		seat->grab.start_box.y + seat->grab.start_box.height / 2.0;

	seat->grab.mode = SWEETS_GRAB_NONE;
	seat->grab.view = NULL;
	seat->grab.edges = WLR_EDGE_NONE;

	if (resizing) {
		set_view_resizing(view, false);
		// Flush the final size through the layout transaction
		if (!view->floating && view->workspace != NULL) {
			sweets_layout_arrange(seat->compositor);
		}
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
		sweets_grab_end(seat);
	}
}

void sweets_resize_grab_abort(struct sweets_compositor *compositor) {
	struct sweets_seat *seat = compositor->seat;
	if (seat == NULL || seat->grab.mode != SWEETS_GRAB_RESIZE) {
		return;
	}
	// Clear the resizing hint and drop the grab; the disrupting caller
	// re-arranges, so the in-flight round settles on its own
	if (seat->grab.view != NULL) {
		set_view_resizing(seat->grab.view, false);
	}
	seat->grab.mode = SWEETS_GRAB_NONE;
	seat->grab.view = NULL;
	seat->grab.edges = WLR_EDGE_NONE;
}
