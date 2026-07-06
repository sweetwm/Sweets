#include "layout/tiles/dwindle.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
#include "layout/geometry/gaps.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_dwindle_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_slot_list *slots = ctx->slots;
	struct wlr_box area = ctx->area;

	int count = (int)slots->len;
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(ctx->compositor->config, (size_t)count);
	struct wlr_box r = {
		.x = area.x + gaps.outer,
		.y = area.y + gaps.outer,
		.width = area.width - 2 * gaps.outer,
		.height = area.height - 2 * gaps.outer,
	};

	for (size_t i = 0; i < slots->len; i++) {
		int index = (int)i;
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
		sweets_arrange_apply_slot(ctx, &slots->items[i], geo);
	}
}
