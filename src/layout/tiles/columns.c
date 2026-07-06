#include "layout/tiles/columns.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
#include "layout/geometry/columns.h"
#include "layout/geometry/gaps.h"
#include "layout/registry.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_columns_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_slot_list *slots = ctx->slots;

	int count = (int)slots->len;
	if (count == 0) {
		return;
	}

	double total_weight = 0.0;
	for (size_t i = 0; i < slots->len; i++) {
		total_weight += slots->items[i].lead->stack_weight;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(ctx->compositor->config, (size_t)count);

	bool horizontal;
	bool low_first;
	sweets_master_position_axes(
		ctx->workspace->master_position, &horizontal, &low_first);
	bool reversed = !low_first;

	double prefix = 0.0;
	for (size_t i = 0; i < slots->len; i++) {
		double weight = slots->items[i].lead->stack_weight;
		struct wlr_box geo = sweets_columns_slot(ctx->area, gaps, count,
			(int)i, prefix, weight, total_weight, horizontal,
			reversed);
		sweets_arrange_apply_slot(ctx, &slots->items[i], geo);
		prefix += weight;
	}
}
