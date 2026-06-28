#include "layout/tile_resize.h"

#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_MASTER_MIN 10
#define SWEETS_MASTER_MAX 90

#define SWEETS_STACK_MIN 0.1

static int tiled_views(
	struct sweets_workspace *ws, struct sweets_view **master_out) {
	int n = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating) {
			continue;
		}
		if (n == 0) {
			*master_out = view;
		}
		n++;
	}
	return n;
}

double sweets_layout_master_percent(struct sweets_view *view) {
	if (view->workspace == NULL) {
		return 0.0;
	}
	return sweets_workspace_master_percent(view->workspace);
}

// TODO: pointer split drag assumes left master; make orientation-aware
void sweets_layout_resize_split(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx) {
	if (view->floating || view->workspace == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_TILE) {
		return;
	}

	struct sweets_view *master = NULL;
	if (tiled_views(ws, &master) < 2) {
		return; // no master/stack boundary to drag
	}

	// Boundary-facing edges move the split
	if (view == master) {
		if (!(edges & WLR_EDGE_RIGHT)) {
			return;
		}
	} else if (!(edges & WLR_EDGE_LEFT)) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(view->compositor->config, 2);
	int span = output->usable_area.width - 2 * gaps.outer - gaps.inner;
	if (span < 1) {
		return;
	}

	double percent = start_percent + (double)dx * 100.0 / span;
	if (percent < SWEETS_MASTER_MIN) {
		percent = SWEETS_MASTER_MIN;
	}
	if (percent > SWEETS_MASTER_MAX) {
		percent = SWEETS_MASTER_MAX;
	}
	sweets_workspace_set_master_percent(ws, percent);
	sweets_layout_arrange(view->compositor);
}

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_TILE) {
		return NULL;
	}

	bool want_above = edges & WLR_EDGE_TOP;
	struct sweets_view *prev = NULL; // previous non-floating view
	int index = 0;			 // position among non-floating views
	bool seen = false;
	struct sweets_view *cur;
	wl_list_for_each (cur, &ws->views, link) {
		if (cur->floating) {
			continue;
		}
		if (seen) {
			return cur; // first stack window below `view`
		}
		if (cur == view) {
			if (want_above) {
				// Only stack windows have an above stack
				// neighbor
				return index >= 2 ? prev : NULL;
			}
			if (index < 1) {
				return NULL; // master has no stack pair
			}
			seen = true;
			continue;
		}
		prev = cur;
		index++;
	}
	return NULL; // no window below
}

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dy) {
	struct sweets_view *neighbor =
		sweets_layout_stack_neighbor(view, edges);
	if (neighbor == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);

	int count = 0;
	double stack_weight = 0.0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (v->floating) {
			continue;
		}
		if (count > 0) {
			stack_weight += v->stack_weight;
		}
		count++;
	}
	int stack_count = count - 1;
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(view->compositor->config, (size_t)count);
	int stack_h = output->usable_area.height - 2 * gaps.outer -
		      gaps.inner * (stack_count - 1);
	if (stack_h < 1 || stack_weight <= 0.0) {
		return;
	}

	double dw = (double)dy * stack_weight / stack_h;
	if (edges & WLR_EDGE_TOP) {
		dw = -dw;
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
	sweets_layout_arrange(view->compositor);
}
