#include "layout/resize/grid.h"

#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "layout/resize/resize.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_GRID_WEIGHT_MIN 0.1

static struct sweets_workspace *grid_workspace(struct sweets_view *view) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		view->workspace->special ? view->workspace
					 : sweets_output_active_workspace(
						   view->workspace->output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_GRID) {
		return NULL;
	}
	return ws;
}

static int tiled_index(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, struct sweets_view *view, int *count_out) {
	int idx = -1;
	int count = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, v)) {
			continue;
		}
		if (v == view) {
			idx = count;
		}
		count++;
	}
	*count_out = count;
	return idx;
}

static struct sweets_view *view_at_index(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, int target) {
	int idx = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, v)) {
			continue;
		}
		if (idx == target) {
			return v;
		}
		idx++;
	}
	return NULL;
}

// Total column weight of the row holding tiled `idx`
static double row_weight_sum(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, int idx, int count) {
	int cols;
	int rows;
	sweets_resize_grid_dims(count, &cols, &rows);
	int row = idx / cols;
	int lo = row * cols;
	int hi = lo + sweets_resize_grid_row_items(row, cols, rows, count);
	double sum = 0.0;
	int i = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, v)) {
			continue;
		}
		if (i >= lo && i < hi) {
			sum += v->grid_weight;
		}
		i++;
	}
	return sum;
}

static int grid_cols(int count) {
	int cols;
	int rows;
	sweets_resize_grid_dims(count, &cols, &rows);
	return cols;
}

bool sweets_layout_grid_drag_start(struct sweets_view *view, uint32_t edges,
	double *col_self, double *col_other, double *row_self,
	double *row_other) {
	*col_self = 0.0;
	*col_other = 0.0;
	*row_self = 0.0;
	*row_other = 0.0;
	struct sweets_workspace *ws = grid_workspace(view);
	if (ws == NULL) {
		return false;
	}
	int count = 0;
	int idx = tiled_index(view->compositor, ws, view, &count);
	if (idx < 0) {
		return true;
	}
	int sign;
	int cn = sweets_resize_grid_col_neighbor(idx, count, edges, &sign);
	struct sweets_view *neighbor =
		cn >= 0 ? view_at_index(view->compositor, ws, cn) : NULL;
	*col_self = view->grid_weight;
	*col_other = neighbor != NULL ? neighbor->grid_weight : 0.0;

	int row = idx / grid_cols(count);
	*row_self = sweets_workspace_grid_row_weight(ws, row);
	int nrow = sweets_resize_grid_row_neighbor(idx, count, edges, &sign);
	*row_other =
		nrow >= 0 ? sweets_workspace_grid_row_weight(ws, nrow) : 0.0;
	return true;
}

void sweets_layout_resize_grid(struct sweets_view *view, uint32_t edges,
	double start_col_self, double start_col_other, double start_row_self,
	double start_row_other, int dx, int dy) {
	struct sweets_workspace *ws = grid_workspace(view);
	if (ws == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	int count = 0;
	int idx = tiled_index(compositor, ws, view, &count);
	if (idx < 0) {
		return;
	}
	int cols;
	int rows;
	sweets_resize_grid_dims(count, &cols, &rows);
	int row = idx / cols;
	int row_items = sweets_resize_grid_row_items(row, cols, rows, count);

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	struct wlr_box area = ws->output->usable_area;
	bool changed = false;

	int csign;
	int cn = sweets_resize_grid_col_neighbor(idx, count, edges, &csign);
	struct sweets_view *neighbor =
		cn >= 0 ? view_at_index(compositor, ws, cn) : NULL;
	if (neighbor != NULL) {
		int span = area.width - 2 * gaps.outer -
			   (row_items - 1) * gaps.inner;
		double self;
		double other;
		if (sweets_resize_grid_pair(dx, csign, span,
			    row_weight_sum(compositor, ws, idx, count),
			    start_col_self, start_col_other,
			    SWEETS_GRID_WEIGHT_MIN, &self, &other)) {
			view->grid_weight = self;
			neighbor->grid_weight = other;
			changed = true;
		}
	}

	int rsign;
	int nrow = sweets_resize_grid_row_neighbor(idx, count, edges, &rsign);
	if (nrow >= 0) {
		int span =
			area.height - 2 * gaps.outer - (rows - 1) * gaps.inner;
		double row_total = 0.0;
		for (int r = 0; r < rows; r++) {
			row_total += sweets_workspace_grid_row_weight(ws, r);
		}
		double self;
		double other;
		if (sweets_resize_grid_pair(dy, rsign, span, row_total,
			    start_row_self, start_row_other,
			    SWEETS_GRID_WEIGHT_MIN, &self, &other)) {
			sweets_workspace_set_grid_row_weight(ws, row, self);
			sweets_workspace_set_grid_row_weight(ws, nrow, other);
			changed = true;
		}
	}

	if (changed) {
		sweets_layout_arrange(compositor);
	}
}

bool sweets_layout_resize_grid_keyboard(
	struct sweets_view *view, bool vertical, bool grow) {
	struct sweets_workspace *ws = grid_workspace(view);
	if (ws == NULL) {
		return false;
	}
	int count = 0;
	int idx = tiled_index(view->compositor, ws, view, &count);
	if (idx < 0) {
		return false;
	}
	int sign;
	if (!vertical) {
		// Prefer the right neighbor, fall back to the left one
		int cn = sweets_resize_grid_col_neighbor(
			idx, count, WLR_EDGE_RIGHT, &sign);
		if (cn < 0) {
			cn = sweets_resize_grid_col_neighbor(
				idx, count, WLR_EDGE_LEFT, &sign);
		}
		struct sweets_view *neighbor =
			cn >= 0 ? view_at_index(view->compositor, ws, cn)
				: NULL;
		return neighbor != NULL &&
		       sweets_resize_stack_pair(&view->grid_weight,
			       &neighbor->grid_weight, grow);
	}

	int row = idx / grid_cols(count);
	// Prefer the row below, fall back to the row above
	int nrow = sweets_resize_grid_row_neighbor(
		idx, count, WLR_EDGE_BOTTOM, &sign);
	if (nrow < 0) {
		nrow = sweets_resize_grid_row_neighbor(
			idx, count, WLR_EDGE_TOP, &sign);
	}
	if (nrow < 0) {
		return false;
	}
	double self = sweets_workspace_grid_row_weight(ws, row);
	double other = sweets_workspace_grid_row_weight(ws, nrow);
	if (!sweets_resize_stack_pair(&self, &other, grow)) {
		return false;
	}
	sweets_workspace_set_grid_row_weight(ws, row, self);
	sweets_workspace_set_grid_row_weight(ws, nrow, other);
	return true;
}
