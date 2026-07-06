#include "layout/tiles/monocle.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
#include "layout/geometry/gaps.h"

// Monocle is a whole-workspace tabbed group (kept in sync by the group layer),
// so the arrange just hands every slot the full usable area; the group reserves
// its own tab strip in apply_slot
void sweets_layout_monocle_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_slot_list *slots = ctx->slots;
	if (slots->len == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(ctx->compositor->config, 1);
	struct wlr_box geo = {
		.x = ctx->area.x + gaps.outer,
		.y = ctx->area.y + gaps.outer,
		.width = ctx->area.width - 2 * gaps.outer,
		.height = ctx->area.height - 2 * gaps.outer,
	};

	for (size_t i = 0; i < slots->len; i++) {
		sweets_arrange_apply_slot(ctx, &slots->items[i], geo);
	}
}
