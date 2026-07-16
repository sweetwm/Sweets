#include "layout/resize/centered_master.h"

#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "layout/resize/common.h"
#include "layout/resize/resize.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_STACK_MIN 0.1

static struct sweets_view *tiled_view_at(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, int target) {
	int i = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, v)) {
			continue;
		}
		if (i == target) {
			return v;
		}
		i++;
	}
	return NULL;
}

// Window count and total stack_weight of the side column holding tiled `idx`
static void column_stats(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, int idx, int *n_out, double *weight_out) {
	int parity = (idx - 1) % 2; // 0=right column, 1=left column
	int n = 0;
	double weight = 0.0;
	int i = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, v)) {
			continue;
		}
		if (i >= 1 && (i - 1) % 2 == parity) {
			n++;
			weight += v->stack_weight;
		}
		i++;
	}
	*n_out = n;
	*weight_out = weight;
}

struct sweets_view *sweets_layout_centered_stack_neighbor(
	struct sweets_view *view, uint32_t edges) {
	struct sweets_workspace *ws = sweets_resize_workspace_for(
		view, SWEETS_LAYOUT_CENTERED_MASTER);
	if (ws == NULL) {
		return NULL;
	}
	int count = 0;
	int idx = sweets_resize_tiled_index(view->compositor, ws, view, &count);
	int target = sweets_resize_centered_stack_neighbor(idx, count, edges);
	if (target < 0) {
		return NULL;
	}
	return tiled_view_at(view->compositor, ws, target);
}

void sweets_layout_resize_centered_stack(struct sweets_view *view,
	uint32_t edges, double start_self, double start_other, int dx, int dy) {
	struct sweets_view *neighbor =
		sweets_layout_centered_stack_neighbor(view, edges);
	if (neighbor == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_workspace *ws = sweets_resize_workspace_for(
		view, SWEETS_LAYOUT_CENTERED_MASTER);
	int count = 0;
	int idx = sweets_resize_tiled_index(compositor, ws, view, &count);

	int n = 0;
	double total = 0.0;
	column_stats(compositor, ws, idx, &n, &total);

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int col_h = ws->output->usable_area.height - 2 * gaps.outer;
	int avail =
		col_h - gaps.inner * (n - 1); // column height minus inner gaps
	if (avail < 1 || total <= 0.0) {
		return;
	}

	// Columns always stack along Y; convert the drag to a weight transfer
	double dw = (double)sweets_resize_stack_delta(false, dx, dy) * total /
		    avail;
	if (edges & WLR_EDGE_TOP) {
		dw = -dw; // dragging the upper edge inverts the transfer
	}
	double pair = start_self + start_other;
	double self_w = start_self + dw;
	if (self_w < SWEETS_STACK_MIN) {
		self_w = SWEETS_STACK_MIN;
	}
	if (self_w > pair - SWEETS_STACK_MIN) {
		self_w = pair - SWEETS_STACK_MIN;
	}
	view->stack_weight = self_w;
	neighbor->stack_weight = pair - self_w;
	sweets_layout_arrange(compositor);
}

void sweets_layout_resize_centered(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy) {
	(void)dy; // width-only resize in v1
	struct sweets_workspace *ws = sweets_resize_workspace_for(
		view, SWEETS_LAYOUT_CENTERED_MASTER);
	if (ws == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	int count = 0;
	int idx = sweets_resize_tiled_index(compositor, ws, view, &count);
	if (idx < 0 || count < 2) {
		return; // no master/stack boundary to drag
	}

	// First stack window goes right, matching the arrange order
	bool right_column = (idx - 1) % 2 == 0;
	int mdelta = sweets_resize_centered_delta(
		idx == 0, right_column, count, edges, dx);
	if (mdelta == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int span = ws->output->usable_area.width - 2 * gaps.outer - gaps.inner;
	if (span < 1) {
		return;
	}
	double percent = sweets_resize_clamp_percent(
		start_percent + (double)mdelta * 100.0 / span);
	if (percent == sweets_workspace_master_percent(ws)) {
		return;
	}
	sweets_workspace_set_master_percent(ws, percent);
	sweets_layout_arrange(compositor);
}
