#include "layout/tiles/grid.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static int grid_offset(int avail, double prefix, double total) {
	if (total <= 0.0) {
		return 0;
	}
	double frac = prefix / total;
	if (frac < 0.0) {
		frac = 0.0;
	} else if (frac > 1.0) {
		frac = 1.0;
	}
	return (int)(avail * frac);
}

static double row_weight_sum(struct sweets_compositor *compositor,
	struct wl_list *views, int lo, int hi) {
	double sum = 0.0;
	int idx = 0;
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		if (idx >= lo && idx < hi) {
			sum += view->grid_weight;
		}
		idx++;
	}
	return sum;
}

void sweets_layout_grid_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct sweets_workspace *ws = ctx->workspace;
	struct wl_list *views = &ws->views;
	struct wlr_box area = ctx->area;

	int count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, view)) {
			count++;
		}
	}
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int ax = area.x + gaps.outer;
	int ay = area.y + gaps.outer;
	int aw = area.width - 2 * gaps.outer;
	int ah = area.height - 2 * gaps.outer;

	// cols = ceil(sqrt(count)); rows holds the remaining windows
	int cols = 1;
	while (cols * cols < count) {
		cols++;
	}
	int rows = (count + cols - 1) / cols;

	int avail_h = ah - (rows - 1) * gaps.inner;
	double row_total = 0.0;
	for (int r = 0; r < rows; r++) {
		row_total += sweets_workspace_grid_row_weight(ws, r);
	}

	int cur_row = -1;
	int row_y = 0;
	int row_h = 0;
	int row_items = 0;
	int avail_w = 0;
	double col_total = 0.0;
	double col_prefix = 0.0;

	int index = 0;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		int row = index / cols;
		int col = index % cols;
		if (row != cur_row) {
			cur_row = row;
			// The last row may be short, stretch its windows
			row_items = (row == rows - 1)
					    ? count - cols * (rows - 1)
					    : cols;
			double rprefix = 0.0;
			for (int r = 0; r < row; r++) {
				rprefix +=
					sweets_workspace_grid_row_weight(ws, r);
			}
			double rweight =
				sweets_workspace_grid_row_weight(ws, row);
			row_y = ay + grid_offset(avail_h, rprefix, row_total) +
				row * gaps.inner;
			row_h = ay +
				grid_offset(
					avail_h, rprefix + rweight, row_total) +
				row * gaps.inner - row_y;
			int lo = row * cols;
			col_total = row_weight_sum(
				compositor, views, lo, lo + row_items);
			avail_w = aw - (row_items - 1) * gaps.inner;
			col_prefix = 0.0;
		}
		int x0 = ax + grid_offset(avail_w, col_prefix, col_total) +
			 col * gaps.inner;
		int x1 = ax +
			 grid_offset(avail_w, col_prefix + view->grid_weight,
				 col_total) +
			 col * gaps.inner;
		col_prefix += view->grid_weight;

		struct wlr_box geo = {
			.x = x0, .y = row_y, .width = x1 - x0, .height = row_h};
		sweets_arrange_apply_geometry(compositor, view, geo);
		index++;
	}
}
