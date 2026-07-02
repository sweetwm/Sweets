#include "layout/geometry/columns.h"

#include <wlr/util/box.h>

static int columns_offset(int avail, double prefix, double total) {
	if (total <= 0.0) {
		return 0;
	}
	double frac = prefix / total;
	if (frac < 0.0) {
		frac = 0.0;
	} else if (frac > 1.0) {
		frac = 1.0;
	}
	return (int)(avail * frac);
}

struct wlr_box sweets_columns_slot(struct wlr_box area,
	struct sweets_resolved_gaps gaps, int count, int index,
	double prefix_weight, double self_weight, double total_weight,
	bool horizontal, bool reversed) {
	if (count <= 0 || index < 0 || index >= count) {
		return (struct wlr_box){0};
	}
	int primary_origin = horizontal ? area.x : area.y;
	int primary_span = horizontal ? area.width : area.height;
	int cross_origin = horizontal ? area.y : area.x;
	int cross_span = horizontal ? area.height : area.width;

	int pos = reversed ? count - 1 - index : index;
	double prefix = reversed ? total_weight - prefix_weight - self_weight
				 : prefix_weight;

	int avail = primary_span - 2 * gaps.outer - gaps.inner * (count - 1);
	int base = primary_origin + gaps.outer + pos * gaps.inner;
	int lo = base + columns_offset(avail, prefix, total_weight);
	int hi = base +
		 columns_offset(avail, prefix + self_weight, total_weight);

	int cross_lo = cross_origin + gaps.outer;
	int cross_ext = cross_span - 2 * gaps.outer;

	if (horizontal) {
		return (struct wlr_box){.x = lo,
			.y = cross_lo,
			.width = hi - lo,
			.height = cross_ext};
	}
	return (struct wlr_box){
		.x = cross_lo, .y = lo, .width = cross_ext, .height = hi - lo};
}
