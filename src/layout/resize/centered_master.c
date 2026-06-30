#include "layout/resize/centered_master.h"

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

static struct sweets_workspace *centered_workspace(struct sweets_view *view) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		view->workspace->special ? view->workspace
					 : sweets_output_active_workspace(
						   view->workspace->output);
	if (view->workspace != ws ||
		ws->layout != SWEETS_LAYOUT_CENTERED_MASTER) {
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

void sweets_layout_resize_centered(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy) {
	(void)dy; // width-only resize in v1
	struct sweets_workspace *ws = centered_workspace(view);
	if (ws == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	int count = 0;
	int idx = tiled_index(compositor, ws, view, &count);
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
	double percent =
		clamp_percent(start_percent + (double)mdelta * 100.0 / span);
	if (percent == sweets_workspace_master_percent(ws)) {
		return;
	}
	sweets_workspace_set_master_percent(ws, percent);
	sweets_layout_arrange(compositor);
}
