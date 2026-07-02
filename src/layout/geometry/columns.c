#include "layout/geometry/columns.h"

#include <wlr/util/box.h>

struct wlr_box sweets_columns_slot(struct wlr_box area,
	struct sweets_resolved_gaps gaps, int count, int index) {
	if (count <= 0 || index < 0 || index >= count) {
		return (struct wlr_box){0};
	}
	int y = area.y + gaps.outer;
	int h = area.height - 2 * gaps.outer;
	int avail_w = area.width - 2 * gaps.outer - gaps.inner * (count - 1);
	int base_w = avail_w / count;

	int x = area.x + gaps.outer + index * (base_w + gaps.inner);
	int right = area.x + area.width - gaps.outer;
	// Last column takes the rounding remainder so columns fill exactly
	int w = index == count - 1 ? right - x : base_w;

	return (struct wlr_box){.x = x, .y = y, .width = w, .height = h};
}
