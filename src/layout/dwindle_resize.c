#include "layout/dwindle_resize.h"

#include "compositor/compositor.h"
#include "layout/arrange_internal.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "layout/resize.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

double sweets_layout_dwindle_secondary(struct sweets_view *view) {
	if (view->workspace == NULL) {
		return 0.0;
	}
	return sweets_workspace_dwindle_secondary(view->workspace);
}

// Index of `view` among tiled views, and the tiled count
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

void sweets_layout_resize_dwindle(struct sweets_view *view, uint32_t edges,
	double start_master, double start_secondary, int dx, int dy) {
	if (view->floating || view->workspace == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_DWINDLE) {
		return;
	}

	int count = 0;
	int idx = tiled_index(compositor, ws, view, &count);
	if (idx < 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int width_span =
		output->usable_area.width - 2 * gaps.outer - gaps.inner;
	int height_span =
		output->usable_area.height - 2 * gaps.outer - gaps.inner;

	struct sweets_dwindle_drag drag =
		sweets_resize_dwindle(idx, count, edges, start_master,
			start_secondary, dx, dy, width_span, height_span);
	if (!drag.master && !drag.secondary) {
		return;
	}
	if (drag.master) {
		sweets_workspace_set_master_percent(ws, drag.master_pct);
	}
	if (drag.secondary) {
		sweets_workspace_set_dwindle_secondary(ws, drag.secondary_pct);
	}
	sweets_layout_arrange(compositor);
}
