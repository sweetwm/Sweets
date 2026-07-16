#include "layout/resize/common.h"

#include "layout/arrange/internal.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_RESIZE_PERCENT_MIN 10.0
#define SWEETS_RESIZE_PERCENT_MAX 90.0

struct sweets_workspace *sweets_resize_workspace_for(
	struct sweets_view *view, enum sweets_layout_kind layout) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		view->workspace->special ? view->workspace
					 : sweets_output_active_workspace(
						   view->workspace->output);
	if (view->workspace != ws || ws->layout != layout) {
		return NULL;
	}
	return ws;
}

int sweets_resize_tiled_index(struct sweets_compositor *compositor,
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

double sweets_resize_clamp_percent(double percent) {
	if (percent < SWEETS_RESIZE_PERCENT_MIN) {
		return SWEETS_RESIZE_PERCENT_MIN;
	}
	if (percent > SWEETS_RESIZE_PERCENT_MAX) {
		return SWEETS_RESIZE_PERCENT_MAX;
	}
	return percent;
}
