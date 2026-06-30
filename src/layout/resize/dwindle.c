#include "layout/resize/dwindle.h"

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "layout/resize/resize.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_MASTER_MIN 10.0
#define SWEETS_MASTER_MAX 90.0

static double clamp_percent(double percent) {
	if (percent < SWEETS_MASTER_MIN) {
		return SWEETS_MASTER_MIN;
	}
	if (percent > SWEETS_MASTER_MAX) {
		return SWEETS_MASTER_MAX;
	}
	return percent;
}

static struct sweets_workspace *dwindle_workspace(struct sweets_view *view) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		view->workspace->special ? view->workspace
					 : sweets_output_active_workspace(
						   view->workspace->output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_DWINDLE) {
		return NULL;
	}
	return ws;
}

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

bool sweets_layout_dwindle_drag_start(struct sweets_view *view, uint32_t edges,
	double *vertical_ratio, double *horizontal_ratio) {
	*vertical_ratio = 0.0;
	*horizontal_ratio = 0.0;
	struct sweets_workspace *ws = dwindle_workspace(view);
	if (ws == NULL) {
		return false;
	}
	int count = 0;
	int idx = tiled_index(view->compositor, ws, view, &count);
	if (idx < 0) {
		return true;
	}
	struct sweets_dwindle_targets t =
		sweets_dwindle_drag_targets(idx, count, edges);
	if (t.vertical >= 0) {
		*vertical_ratio =
			sweets_workspace_dwindle_ratio(ws, t.vertical);
	}
	if (t.horizontal >= 0) {
		*horizontal_ratio =
			sweets_workspace_dwindle_ratio(ws, t.horizontal);
	}
	return true;
}

void sweets_layout_resize_dwindle(struct sweets_view *view, uint32_t edges,
	double start_vertical, double start_horizontal, int dx, int dy) {
	struct sweets_workspace *ws = dwindle_workspace(view);
	if (ws == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	int count = 0;
	int idx = tiled_index(compositor, ws, view, &count);
	if (idx < 0) {
		return;
	}
	struct sweets_dwindle_targets t =
		sweets_dwindle_drag_targets(idx, count, edges);
	if (t.vertical < 0 && t.horizontal < 0) {
		return;
	}

	int splits = count - 1;
	if (splits > SWEETS_DWINDLE_MAX_SPLITS) {
		splits = SWEETS_DWINDLE_MAX_SPLITS;
	}
	double ratios[SWEETS_DWINDLE_MAX_SPLITS];
	for (int j = 0; j < splits; j++) {
		ratios[j] = sweets_workspace_dwindle_ratio(ws, j);
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	struct wlr_box area = ws->output->usable_area;

	bool changed = false;
	if (t.vertical >= 0 && t.vertical < splits) {
		int span = sweets_dwindle_split_span(area.width, area.height,
			gaps.outer, gaps.inner, ratios, splits, t.vertical);
		if (span > 0) {
			sweets_workspace_set_dwindle_ratio(ws, t.vertical,
				clamp_percent(start_vertical +
					      (double)dx * 100.0 / span));
			changed = true;
		}
	}
	if (t.horizontal >= 0 && t.horizontal < splits) {
		int span = sweets_dwindle_split_span(area.width, area.height,
			gaps.outer, gaps.inner, ratios, splits, t.horizontal);
		if (span > 0) {
			sweets_workspace_set_dwindle_ratio(ws, t.horizontal,
				clamp_percent(start_horizontal +
					      (double)dy * 100.0 / span));
			changed = true;
		}
	}
	if (changed) {
		sweets_layout_arrange(compositor);
	}
}
