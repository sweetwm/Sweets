#include "layout/tile.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange_internal.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_tile_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct sweets_workspace *workspace = ctx->workspace;
	struct wlr_box area = ctx->area;
	struct wl_list *views = &workspace->views;

	int count = 0;
	double stack_weight = 0.0;
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		if (count > 0) {
			stack_weight += view->stack_weight;
		}
		count++;
	}
	if (count == 0) {
		return;
	}

	int stack_count = count - 1;
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int master_w = sweets_layout_master_width(compositor->config,
		area.width, count, sweets_workspace_master_percent(workspace));
	int stack_w = area.width - 2 * gaps.outer - gaps.inner - master_w;
	int stack_h =
		area.height - 2 * gaps.outer - gaps.inner * (stack_count - 1);

	int index = 0;
	int stack_y = area.y + gaps.outer;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		struct wlr_box geo;
		if (index == 0) {
			geo.x = area.x + gaps.outer;
			geo.y = area.y + gaps.outer;
			geo.width = master_w;
			geo.height = area.height - 2 * gaps.outer;
		} else {
			int si = index - 1;
			geo.x = area.x + gaps.outer + master_w + gaps.inner;
			geo.y = stack_y;
			geo.width = stack_w;

			if (si == stack_count - 1) {
				geo.height =
					(area.y + area.height - gaps.outer) -
					stack_y;
			} else {
				geo.height = (int)((double)stack_h *
						   view->stack_weight /
						   stack_weight);
			}
			stack_y += geo.height + gaps.inner;
		}
		sweets_arrange_apply_geometry(compositor, view, geo);
		index++;
	}
}
