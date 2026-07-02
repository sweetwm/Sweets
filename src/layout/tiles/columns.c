#include "layout/tiles/columns.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/columns.h"
#include "layout/geometry/gaps.h"
#include "layout/registry.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_columns_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct wl_list *views = &ctx->workspace->views;

	int count = 0;
	double total_weight = 0.0;
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, view)) {
			count++;
			total_weight += view->stack_weight;
		}
	}
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);

	bool horizontal;
	bool low_first;
	sweets_master_position_axes(
		ctx->workspace->master_position, &horizontal, &low_first);
	bool reversed = !low_first;

	int index = 0;
	double prefix = 0.0;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		struct wlr_box geo = sweets_columns_slot(ctx->area, gaps, count,
			index, prefix, view->stack_weight, total_weight,
			horizontal, reversed);
		sweets_arrange_apply_geometry(compositor, view, geo);
		prefix += view->stack_weight;
		index++;
	}
}
