#include "layout/tiles/tiles.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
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

static double row_weight_sum(struct sweets_slot_list *slots, int lo, int hi) {
	double sum = 0.0;
	for (int i = lo; i < hi && i < (int)slots->len; i++) {
		sum += slots->items[i].lead->grid_weight;
	}
	return sum;
}

void sweets_layout_grid_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_workspace *ws = ctx->workspace;
	struct sweets_slot_list *slots = ctx->slots;
	struct wlr_box area = ctx->area;

	int count = (int)slots->len;
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(ctx->compositor->config, (size_t)count);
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

	for (size_t i = 0; i < slots->len; i++) {
		struct sweets_view *view = slots->items[i].lead;
		int index = (int)i;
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
			col_total = row_weight_sum(slots, lo, lo + row_items);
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
		sweets_arrange_apply_slot(ctx, &slots->items[i], geo);
	}
}
