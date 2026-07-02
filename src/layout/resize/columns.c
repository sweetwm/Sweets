#include "layout/resize/columns.h"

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

#define SWEETS_COLUMNS_WEIGHT_MIN 0.1

static struct sweets_workspace *columns_workspace(struct sweets_view *view) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		view->workspace->special ? view->workspace
					 : sweets_output_active_workspace(
						   view->workspace->output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_COLUMNS) {
		return NULL;
	}
	return ws;
}

static void columns_axis(
	struct sweets_workspace *ws, bool *horizontal, bool *reversed) {
	bool low_first;
	sweets_master_position_axes(
		ws->master_position, horizontal, &low_first);
	*reversed = !low_first;
}

static void list_neighbors(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, struct sweets_view *view,
	struct sweets_view **prev_out, struct sweets_view **next_out) {
	*prev_out = NULL;
	*next_out = NULL;
	struct sweets_view *prev = NULL;
	bool seen = false;
	struct sweets_view *cur;
	wl_list_for_each (cur, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, cur)) {
			continue;
		}
		if (seen) {
			*next_out = cur;
			return;
		}
		if (cur == view) {
			*prev_out = prev;
			seen = true;
			continue;
		}
		prev = cur;
	}
}

struct sweets_view *sweets_layout_columns_neighbor(
	struct sweets_view *view, uint32_t edges) {
	struct sweets_workspace *ws = columns_workspace(view);
	if (ws == NULL) {
		return NULL;
	}
	bool horizontal;
	bool reversed;
	columns_axis(ws, &horizontal, &reversed);
	uint32_t low_edge = horizontal ? WLR_EDGE_LEFT : WLR_EDGE_TOP;
	uint32_t high_edge = horizontal ? WLR_EDGE_RIGHT : WLR_EDGE_BOTTOM;

	struct sweets_view *prev;
	struct sweets_view *next;
	list_neighbors(view->compositor, ws, view, &prev, &next);
	struct sweets_view *high = reversed ? prev : next;
	struct sweets_view *low = reversed ? next : prev;

	if (edges & high_edge) {
		return high;
	}
	if (edges & low_edge) {
		return low;
	}
	return NULL;
}

static int columns_totals(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, double *total_weight) {
	int count = 0;
	*total_weight = 0.0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, v)) {
			continue;
		}
		*total_weight += v->stack_weight;
		count++;
	}
	return count;
}

void sweets_layout_resize_columns(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dx, int dy) {
	struct sweets_view *neighbor =
		sweets_layout_columns_neighbor(view, edges);
	if (neighbor == NULL) {
		return;
	}
	struct sweets_workspace *ws = columns_workspace(view);
	struct sweets_compositor *compositor = view->compositor;
	bool horizontal;
	bool reversed;
	columns_axis(ws, &horizontal, &reversed);

	double total_weight = 0.0;
	int count = columns_totals(compositor, ws, &total_weight);
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int usable = horizontal ? ws->output->usable_area.width
				: ws->output->usable_area.height;
	int span = usable - 2 * gaps.outer - gaps.inner * (count - 1);
	if (span < 1 || total_weight <= 0.0) {
		return;
	}

	uint32_t low_edge = horizontal ? WLR_EDGE_LEFT : WLR_EDGE_TOP;
	int delta = horizontal ? dx : dy;
	double dw = (double)delta * total_weight / span;
	if (edges & low_edge) {
		dw = -dw;
	}
	double pair = start_self + start_other;
	double self_w = start_self + dw;
	if (self_w < SWEETS_COLUMNS_WEIGHT_MIN) {
		self_w = SWEETS_COLUMNS_WEIGHT_MIN;
	}
	if (self_w > pair - SWEETS_COLUMNS_WEIGHT_MIN) {
		self_w = pair - SWEETS_COLUMNS_WEIGHT_MIN;
	}
	view->stack_weight = self_w;
	neighbor->stack_weight = pair - self_w;
	sweets_layout_arrange(compositor);
}

bool sweets_layout_resize_columns_keyboard(
	struct sweets_view *view, bool vertical, bool grow) {
	struct sweets_workspace *ws = columns_workspace(view);
	if (ws == NULL) {
		return false;
	}
	bool horizontal;
	bool reversed;
	columns_axis(ws, &horizontal, &reversed);
	// Only the axis the columns run along is resizable
	if (vertical == horizontal) {
		return false;
	}
	uint32_t high_edge = horizontal ? WLR_EDGE_RIGHT : WLR_EDGE_BOTTOM;
	uint32_t low_edge = horizontal ? WLR_EDGE_LEFT : WLR_EDGE_TOP;
	// Prefer the high-side neighbor, fall back to the low-side one
	struct sweets_view *neighbor =
		sweets_layout_columns_neighbor(view, high_edge);
	if (neighbor == NULL) {
		neighbor = sweets_layout_columns_neighbor(view, low_edge);
	}
	return neighbor != NULL && sweets_resize_stack_pair(&view->stack_weight,
					   &neighbor->stack_weight, grow);
}
