#include "layout/tiles/dwindle.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_dwindle_arrange(struct sweets_arrange_ctx *ctx) {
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
	struct wlr_box r = {
		.x = area.x + gaps.outer,
		.y = area.y + gaps.outer,
		.width = area.width - 2 * gaps.outer,
		.height = area.height - 2 * gaps.outer,
	};

	int index = 0;
	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		struct wlr_box geo = r;
		if (index < count - 1) {
			// Each split's ratio; 50/50 by default, master for
			// split 0
			double ratio = sweets_workspace_dwindle_ratio(
				ctx->workspace, index);
			if (index % 2 == 0) {
				int avail = r.width - gaps.inner;
				int w = (int)(avail * ratio / 100.0);
				geo.width = w;
				r.x += w + gaps.inner;
				r.width -= w + gaps.inner;
			} else {
				int avail = r.height - gaps.inner;
				int h = (int)(avail * ratio / 100.0);
				geo.height = h;
				r.y += h + gaps.inner;
				r.height -= h + gaps.inner;
			}
		}
		sweets_arrange_apply_geometry(compositor, view, geo);
		index++;
	}
}
