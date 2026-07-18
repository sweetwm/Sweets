#include "layout/resize/handlers.h"

#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/resize/resize.h"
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

// Whether the stack runs along X for `ws` (top/bottom master)
static bool stack_horizontal(struct sweets_workspace *ws) {
	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		ws->master_position, &horizontal, &master_low);
	return !horizontal;
}

// Edge of a tiled view that faces the master/stack divider
static uint32_t divider_edge(bool horizontal, bool toward_high) {
	if (horizontal) {
		return toward_high ? WLR_EDGE_RIGHT : WLR_EDGE_LEFT;
	}
	return toward_high ? WLR_EDGE_BOTTOM : WLR_EDGE_TOP;
}

void sweets_layout_resize_split(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy) {
	if (view->floating || view->workspace == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != ws ||
		(ws->layout != SWEETS_LAYOUT_TILE &&
			ws->layout != SWEETS_LAYOUT_DECK)) {
		return;
	}

	struct sweets_view *master = NULL;
	if (tiled_views(ws, &master) < 2) {
		return; // no master/stack boundary to drag
	}

	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		ws->master_position, &horizontal, &master_low);

	uint32_t master_edge = divider_edge(horizontal, master_low);
	uint32_t stack_edge = divider_edge(horizontal, !master_low);
	if (view == master) {
		if (!(edges & master_edge)) {
			return;
		}
	} else if (!(edges & stack_edge)) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(view->compositor->config, 2);
	int usable = horizontal ? output->usable_area.width
				: output->usable_area.height;
	int span = usable - 2 * gaps.outer - gaps.inner;
	if (span < 1) {
		return;
	}

	int delta = sweets_resize_split_delta(horizontal, master_low, dx, dy);
	double percent = start_percent + (double)delta * 100.0 / span;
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

	uint32_t prev_edge =
		stack_horizontal(ws) ? WLR_EDGE_LEFT : WLR_EDGE_TOP;
	bool want_above = edges & prev_edge;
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
	double start_self, double start_other, int dx, int dy) {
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
	bool horizontal = stack_horizontal(ws);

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

	int cross = horizontal ? output->usable_area.width
			       : output->usable_area.height;
	int stack_span =
		cross - 2 * gaps.outer - gaps.inner * (stack_count - 1);
	if (stack_span < 1 || stack_weight <= 0.0) {
		return;
	}

	int cross_delta = sweets_resize_stack_delta(horizontal, dx, dy);
	double dw = (double)cross_delta * stack_weight / stack_span;
	// Dragging the lower-cross edge inverts the transfer direction
	uint32_t low_edge = horizontal ? WLR_EDGE_LEFT : WLR_EDGE_TOP;
	if (edges & low_edge) {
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
