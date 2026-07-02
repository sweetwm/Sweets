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

struct sweets_view *sweets_layout_columns_neighbor(
	struct sweets_view *view, uint32_t edges) {
	struct sweets_workspace *ws = columns_workspace(view);
	if (ws == NULL) {
		return NULL;
	}
	bool want_left = edges & WLR_EDGE_LEFT;
	bool want_right = edges & WLR_EDGE_RIGHT;
	if (!want_left && !want_right) {
		return NULL;
	}
	struct sweets_view *prev = NULL;
	bool seen = false;
	struct sweets_view *cur;
	wl_list_for_each (cur, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(view->compositor, cur)) {
			continue;
		}
		if (seen) {
			return want_right ? cur : NULL;
		}
		if (cur == view) {
			if (want_left) {
				return prev; // column to the left, if any
			}
			seen = true;
			continue;
		}
		prev = cur;
	}
	return NULL; // no column to the right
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
	double start_self, double start_other, int dx) {
	struct sweets_view *neighbor =
		sweets_layout_columns_neighbor(view, edges);
	if (neighbor == NULL) {
		return;
	}
	struct sweets_workspace *ws = columns_workspace(view);
	struct sweets_compositor *compositor = view->compositor;

	double total_weight = 0.0;
	int count = columns_totals(compositor, ws, &total_weight);
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int span = ws->output->usable_area.width - 2 * gaps.outer -
		   gaps.inner * (count - 1);
	if (span < 1 || total_weight <= 0.0) {
		return;
	}

	double dw = (double)dx * total_weight / span;
	if (edges & WLR_EDGE_LEFT) {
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
	struct sweets_view *view, bool grow) {
	if (columns_workspace(view) == NULL) {
		return false;
	}
	struct sweets_view *neighbor =
		sweets_layout_columns_neighbor(view, WLR_EDGE_RIGHT);
	if (neighbor == NULL) {
		neighbor = sweets_layout_columns_neighbor(view, WLR_EDGE_LEFT);
	}
	return neighbor != NULL && sweets_resize_stack_pair(&view->stack_weight,
					   &neighbor->stack_weight, grow);
}
