#include "layout/tiles/monocle.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
#include "layout/geometry/gaps.h"
#include "layout/geometry/tabbed.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct wlr_box monocle_slot(
	const struct sweets_config *config, struct wlr_box area, bool tabbed) {
	struct sweets_resolved_gaps gaps = sweets_gaps_resolve(config, 1);
	if (tabbed) {
		return sweets_tabbed_content_slot(
			area, gaps.outer, gaps.inner, config->tabbar_height);
	}
	return (struct wlr_box){
		.x = area.x + gaps.outer,
		.y = area.y + gaps.outer,
		.width = area.width - 2 * gaps.outer,
		.height = area.height - 2 * gaps.outer,
	};
}

void sweets_layout_monocle_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_slot_list *slots = ctx->slots;
	if (slots->len == 0) {
		return;
	}

	struct wlr_box geo = monocle_slot(ctx->compositor->config, ctx->area,
		sweets_workspace_tabs_active(ctx->workspace));

	for (size_t i = 0; i < slots->len; i++) {
		sweets_arrange_apply_slot(ctx, &slots->items[i], geo);
	}
}
