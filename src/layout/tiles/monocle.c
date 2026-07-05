#include "layout/tiles/monocle.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/geometry/tabbed.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct wlr_box monocle_slot(
	const struct sweets_config *config, struct wlr_box area, bool tabbed) {
	if (tabbed) {
		return sweets_tabbed_content_slot(area, config->gap_outer,
			config->gap_inner, config->tabbar_height);
	}
	struct sweets_resolved_gaps gaps = sweets_gaps_resolve(config, 1);
	return (struct wlr_box){
		.x = area.x + gaps.outer,
		.y = area.y + gaps.outer,
		.width = area.width - 2 * gaps.outer,
		.height = area.height - 2 * gaps.outer,
	};
}

void sweets_layout_monocle_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct wl_list *views = &ctx->workspace->views;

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

	struct wlr_box geo = monocle_slot(compositor->config, ctx->area,
		sweets_workspace_tabs_active(ctx->workspace));

	wl_list_for_each (view, views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		sweets_arrange_apply_geometry(compositor, view, geo);
	}
}
