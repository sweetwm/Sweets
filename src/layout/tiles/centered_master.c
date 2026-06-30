#include "layout/tiles/centered_master.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

// Column geometry for one centered-master arrange pass
struct centered_columns {
	int master_x, master_w;
	int left_x, left_w, left_n;
	int right_x, right_w, right_n;
	int col_y, col_h;
	int inner;
};

static struct wlr_box column_slot(int x, int w, int col_y, int col_h, int inner,
	int n, int i, int *y, double weight, double total_weight) {
	int avail = col_h - inner * (n - 1);
	int h;
	if (i >= n - 1 || total_weight <= 0.0) {
		h = (col_y + col_h) -
		    *y; // last (or degenerate) absorbs remainder
	} else {
		h = (int)((double)avail * weight / total_weight);
	}
	struct wlr_box box = {.x = x, .y = *y, .width = w, .height = h};
	*y += h + inner;
	return box;
}

static struct centered_columns compute_columns(
	const struct sweets_config *config, struct wlr_box area, int count,
	double master_pct, struct sweets_resolved_gaps gaps) {
	int outer = gaps.outer;
	int inner = gaps.inner;
	int master_ext = sweets_layout_master_extent(
		config, area.width, count, master_pct);

	struct centered_columns c = {
		.col_y = area.y + outer,
		.col_h = area.height - 2 * outer,
		.inner = inner,
		.master_w = master_ext,
	};

	int stack_count = count - 1;
	c.right_n = (stack_count + 1) / 2; // first stack window goes right
	c.left_n = stack_count / 2;

	if (count <= 2) {
		// count==1: master fills; count==2: master + one stack right
		c.master_x = area.x + outer;
		c.right_x = area.x + outer + master_ext + inner;
		c.right_w = area.width - 2 * outer - inner - master_ext;
		return c;
	}

	// Master centered; leftover width split into balanced side columns
	int rest = area.width - 2 * outer - 2 * inner - master_ext;
	c.left_w = rest / 2;
	c.right_w = rest - c.left_w;
	c.left_x = area.x + outer;
	c.master_x = c.left_x + c.left_w + inner;
	c.right_x = c.master_x + master_ext + inner;
	return c;
}

static int count_columns(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, double *right_weight,
	double *left_weight) {
	int count = 0;
	*right_weight = 0.0;
	*left_weight = 0.0;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		if (count >= 1) {
			if ((count - 1) % 2 == 0) {
				*right_weight += view->stack_weight;
			} else {
				*left_weight += view->stack_weight;
			}
		}
		count++;
	}
	return count;
}

void sweets_layout_centered_master_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct sweets_workspace *workspace = ctx->workspace;
	struct wlr_box area = ctx->area;

	double right_weight = 0.0;
	double left_weight = 0.0;
	int count = count_columns(
		compositor, workspace, &right_weight, &left_weight);
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	struct centered_columns c = compute_columns(compositor->config, area,
		count, sweets_workspace_master_percent(workspace), gaps);

	int right_y = c.col_y;
	int left_y = c.col_y;
	int right_i = 0;
	int left_i = 0;
	int index = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		struct wlr_box geo;
		if (index == 0) {
			geo = (struct wlr_box){.x = c.master_x,
				.y = c.col_y,
				.width = c.master_w,
				.height = c.col_h};
		} else if (count == 2) {
			geo = (struct wlr_box){.x = c.right_x,
				.y = c.col_y,
				.width = c.right_w,
				.height = c.col_h};
		} else if ((index - 1) % 2 == 0) {
			geo = column_slot(c.right_x, c.right_w, c.col_y,
				c.col_h, c.inner, c.right_n, right_i++,
				&right_y, view->stack_weight, right_weight);
		} else {
			geo = column_slot(c.left_x, c.left_w, c.col_y, c.col_h,
				c.inner, c.left_n, left_i++, &left_y,
				view->stack_weight, left_weight);
		}
		sweets_arrange_apply_geometry(compositor, view, geo);
		index++;
	}
}
