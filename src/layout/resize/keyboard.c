#include "layout/resize/keyboard.h"

#include <wayland-server-core.h>
#include <wlr/util/edges.h>

#include "anim/workspace_slide.h"
#include "compositor/compositor.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "layout/arrange/internal.h"
#include "layout/layout.h"
#include "layout/resize/centered_master.h"
#include "layout/resize/columns.h"
#include "layout/resize/grid.h"
#include "layout/resize/resize.h"
#include "layout/resize/tile.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static int tiled_view_count(
	struct sweets_workspace *workspace, struct sweets_view **master_out) {
	int count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->floating || view->mode != SWEETS_VIEW_NORMAL) {
			continue;
		}
		if (count == 0) {
			*master_out = view;
		}
		count++;
	}
	return count;
}

// Resize the master/stack split (master grows by master_percent)
static bool resize_master(struct sweets_view *view, bool grow) {
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *workspace =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	struct sweets_view *master = NULL;
	if (tiled_view_count(workspace, &master) < 2) {
		return false;
	}

	double next = sweets_resize_master_percent(
		sweets_workspace_master_percent(workspace), view == master,
		grow);
	if (next == sweets_workspace_master_percent(workspace)) {
		return false;
	}
	sweets_workspace_set_master_percent(workspace, next);
	return true;
}

static bool resize_dwindle(struct sweets_view *view, bool vertical, bool grow) {
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	int idx = -1;
	int count = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		// Match dwindle.c's split indexing exactly
		if (sweets_arrange_view_skips_tiling(view->compositor, v)) {
			continue;
		}
		if (v == view) {
			idx = count;
		}
		count++;
	}
	struct sweets_dwindle_kbd_target t =
		sweets_dwindle_kbd_target(idx, count, vertical);
	if (t.split < 0) {
		return false;
	}
	double cur = sweets_workspace_dwindle_ratio(ws, t.split);
	double next = sweets_resize_master_percent(cur, t.grow_raises, grow);
	if (next == cur) {
		return false;
	}
	sweets_workspace_set_dwindle_ratio(ws, t.split, next);
	return true;
}

static bool resize_stack(struct sweets_view *view, bool grow, bool horizontal) {
	uint32_t prev = horizontal ? WLR_EDGE_LEFT : WLR_EDGE_TOP;
	uint32_t next = horizontal ? WLR_EDGE_RIGHT : WLR_EDGE_BOTTOM;
	struct sweets_view *neighbor = sweets_layout_stack_neighbor(view, prev);
	if (neighbor == NULL) {
		neighbor = sweets_layout_stack_neighbor(view, next);
	}
	return neighbor != NULL && sweets_resize_stack_pair(&view->stack_weight,
					   &neighbor->stack_weight, grow);
}

static bool resize_centered_stack(struct sweets_view *view, bool grow) {
	struct sweets_view *neighbor =
		sweets_layout_centered_stack_neighbor(view, WLR_EDGE_TOP);
	if (neighbor == NULL) {
		neighbor = sweets_layout_centered_stack_neighbor(
			view, WLR_EDGE_BOTTOM);
	}
	return neighbor != NULL && sweets_resize_stack_pair(&view->stack_weight,
					   &neighbor->stack_weight, grow);
}

bool sweets_layout_resize_focused(
	struct sweets_compositor *compositor, bool vertical, bool grow) {
	// A pointer-resize drag owns the layout; keyboard resize stays out
	if (compositor == NULL ||
		compositor->seat->grab.mode == SWEETS_GRAB_RESIZE) {
		return false;
	}
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->floating ||
		view->mode != SWEETS_VIEW_NORMAL || view->workspace == NULL) {
		return false;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *active =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != active) {
		return false;
	}
	bool tile = active->layout == SWEETS_LAYOUT_TILE;
	bool dwindle = active->layout == SWEETS_LAYOUT_DWINDLE;
	bool centered = active->layout == SWEETS_LAYOUT_CENTERED_MASTER;
	bool grid = active->layout == SWEETS_LAYOUT_GRID;
	bool columns = active->layout == SWEETS_LAYOUT_COLUMNS;
	bool deck = active->layout == SWEETS_LAYOUT_DECK;
	if (!tile && !dwindle && !centered && !grid && !columns && !deck) {
		return false;
	}
	sweets_ws_slide_prepare_mutation(output);

	bool changed;
	if (dwindle) {
		changed = resize_dwindle(view, vertical, grow);
	} else if (centered) {
		changed = vertical ? resize_centered_stack(view, grow)
				   : resize_master(view, grow);
	} else if (grid) {
		changed = sweets_layout_resize_grid_keyboard(
			view, vertical, grow);
	} else if (columns) {
		// Only the axis the columns run along responds
		changed = sweets_layout_resize_columns_keyboard(
			view, vertical, grow);
	} else {
		bool horizontal;
		bool master_low;
		sweets_master_position_axes(
			active->master_position, &horizontal, &master_low);
		bool split_vertical = !horizontal;
		bool target_master = vertical == split_vertical;
		if (deck) {
			// The stack shares one slot; only the master split
			// moves
			changed = target_master && resize_master(view, grow);
		} else {
			changed = target_master ? resize_master(view, grow)
						: resize_stack(view, grow,
							  !horizontal);
		}
	}
	if (changed) {
		sweets_layout_arrange(compositor);
	}
	return changed;
}
