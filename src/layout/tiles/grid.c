#include "layout/tiles/grid.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void grid_slice(
	int origin, int span, int gap, int m, int j, int *start, int *size) {
	int base = (span - (m - 1) * gap) / m;
	*start = origin + j * (base + gap);
	*size = (j == m - 1) ? (origin + span) - *start : base;
}

void sweets_layout_grid_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct wl_list *views = &ctx->workspace->views;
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

	int cols = 1;
	while (cols * cols < count) {
		cols++;
	}
	int rows = (count + cols - 1) / cols;

	int index = 0;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		int row = index / cols;
		int col = index % cols;
		// The last row may be short, stretch its windows across the row
		int row_items =
			(row == rows - 1) ? count - cols * (rows - 1) : cols;

		struct wlr_box geo;
		grid_slice(ay, ah, gaps.inner, rows, row, &geo.y, &geo.height);
		grid_slice(
			ax, aw, gaps.inner, row_items, col, &geo.x, &geo.width);
		sweets_arrange_apply_geometry(compositor, view, geo);
		index++;
	}
}
