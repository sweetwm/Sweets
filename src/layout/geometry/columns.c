#include "layout/geometry/columns.h"
#include <wlr/util/box.h>

static int columns_offset(int avail_w, double prefix, double total) {
	if (total <= 0.0) {
		return 0;
	}
	double frac = prefix / total;
	if (frac < 0.0) {
		frac = 0.0;
	} else if (frac > 1.0) {
		frac = 1.0;
	}
	return (int)(avail_w * frac);
}

struct wlr_box sweets_columns_slot(struct wlr_box area,
	struct sweets_resolved_gaps gaps, int count, int index,
	double prefix_weight, double self_weight, double total_weight) {
	if (count <= 0 || index < 0 || index >= count) {
		return (struct wlr_box){0};
	}
	int y = area.y + gaps.outer;
	int h = area.height - 2 * gaps.outer;
	int avail_w = area.width - 2 * gaps.outer - gaps.inner * (count - 1);

	int base = area.x + gaps.outer + index * gaps.inner;
	int x0 = base + columns_offset(avail_w, prefix_weight, total_weight);
	int x1 = base + columns_offset(avail_w, prefix_weight + self_weight,
				total_weight);

	return (struct wlr_box){.x = x0, .y = y, .width = x1 - x0, .height = h};
}
