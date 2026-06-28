#include "layout/monocle.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange_internal.h"
#include "layout/gaps.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_monocle_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct wl_list *views = &ctx->workspace->views;
	struct wlr_box area = ctx->area;

	int count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, view)) {
			count++;
		}
	}
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	struct wlr_box geo = {
		.x = area.x + gaps.outer,
		.y = area.y + gaps.outer,
		.width = area.width - 2 * gaps.outer,
		.height = area.height - 2 * gaps.outer,
	};

	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		sweets_arrange_apply_geometry(compositor, view, geo);
	}
}
