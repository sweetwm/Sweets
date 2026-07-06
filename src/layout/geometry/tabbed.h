#ifndef SWEETS_LAYOUT_GEOMETRY_TABBED_H
#define SWEETS_LAYOUT_GEOMETRY_TABBED_H

#include <stdbool.h>
#include <wlr/util/box.h>

bool sweets_tabbed_bar_box(struct wlr_box area, int gap_outer, int gap_inner,
	int bar_height, struct wlr_box *out);

struct wlr_box sweets_tabbed_content_slot(
	struct wlr_box area, int gap_outer, int gap_inner, int bar_height);

// Clamp the configured inter-tab gap so every tab keeps at least 1px
int sweets_tabbed_effective_gap(int bar_width, int count, int gap);

int sweets_tabbed_segment_index(
	struct wlr_box bar, int count, int gap, double lx);

#endif
