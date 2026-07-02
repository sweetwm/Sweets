#ifndef SWEETS_LAYOUT_GEOMETRY_COLUMNS_H
#define SWEETS_LAYOUT_GEOMETRY_COLUMNS_H

#include <stdbool.h>
#include <wlr/util/box.h>

#include "layout/geometry/gaps.h"

struct wlr_box sweets_columns_slot(struct wlr_box area,
	struct sweets_resolved_gaps gaps, int count, int index,
	double prefix_weight, double self_weight, double total_weight,
	bool horizontal, bool reversed);

#endif
