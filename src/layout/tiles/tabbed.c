#include "layout/tiles/tabbed.h"

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/tabbed.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_tabbed_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct sweets_workspace *workspace = ctx->workspace;
	const struct sweets_config *config = compositor->config;

	// Every tab shares one slot below the strip; occlusion covers the rest
	struct wlr_box slot = sweets_tabbed_content_slot(ctx->area,
		config->gap_outer, config->gap_inner, config->tabbar_height);

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		sweets_arrange_apply_geometry(compositor, view, slot);
	}
}
