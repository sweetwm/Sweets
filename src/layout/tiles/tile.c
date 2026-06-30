#include "layout/tiles/tile.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct wlr_box tile_box(
	bool horizontal, int p, int c, int p_ext, int c_ext) {
	if (horizontal) {
		return (struct wlr_box){
			.x = p, .y = c, .width = p_ext, .height = c_ext};
	}
	return (struct wlr_box){
		.x = c, .y = p, .width = c_ext, .height = p_ext};
}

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

	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		workspace->master_position, &horizontal, &master_low);

	int primary_span = horizontal ? area.width : area.height;
	int cross_span = horizontal ? area.height : area.width;
	int primary_origin = horizontal ? area.x : area.y;
	int cross_origin = horizontal ? area.y : area.x;

	int master_ext =
		sweets_layout_master_extent(compositor->config, primary_span,
			count, sweets_workspace_master_percent(workspace));
	int stack_ext = primary_span - 2 * gaps.outer - gaps.inner - master_ext;
	int cross_inner =
		cross_span - 2 * gaps.outer - gaps.inner * (stack_count - 1);
	int master_cross = cross_span - 2 * gaps.outer;

	int master_p;
	int stack_p;
	if (master_low) {
		master_p = primary_origin + gaps.outer;
		stack_p = primary_origin + gaps.outer + master_ext + gaps.inner;
	} else {
		stack_p = primary_origin + gaps.outer;
		master_p = primary_origin + gaps.outer + stack_ext + gaps.inner;
	}

	int index = 0;
	int stack_c = cross_origin + gaps.outer;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		struct wlr_box geo;
		if (index == 0) {
			geo = tile_box(horizontal, master_p,
				cross_origin + gaps.outer, master_ext,
				master_cross);
		} else {
			int si = index - 1;
			int cext;
			if (si == stack_count - 1) {
				cext = (cross_origin + cross_span -
					       gaps.outer) -
				       stack_c;
			} else {
				cext = (int)((double)cross_inner *
					     view->stack_weight / stack_weight);
			}
			geo = tile_box(
				horizontal, stack_p, stack_c, stack_ext, cext);
			stack_c += cext + gaps.inner;
		}
		sweets_arrange_apply_geometry(compositor, view, geo);
		index++;
	}
}
