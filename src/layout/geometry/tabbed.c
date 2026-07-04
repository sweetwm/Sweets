#include "layout/geometry/tabbed.h"

bool sweets_tabbed_bar_box(struct wlr_box area, int gap_outer, int gap_inner,
	int bar_height, struct wlr_box *out) {
	int width = area.width - 2 * gap_outer;
	// Need room for the strip and at least a sliver of window beneath it
	if (width < 1 || bar_height < 1 ||
		area.height - 2 * gap_outer - bar_height - gap_inner < 1) {
		return false;
	}
	*out = (struct wlr_box){
		.x = area.x + gap_outer,
		.y = area.y + gap_outer,
		.width = width,
		.height = bar_height,
	};
	return true;
}

struct wlr_box sweets_tabbed_content_slot(
	struct wlr_box area, int gap_outer, int gap_inner, int bar_height) {
	int top = area.y + gap_outer;
	int height = area.height - 2 * gap_outer;
	struct wlr_box bar;
	if (sweets_tabbed_bar_box(
		    area, gap_outer, gap_inner, bar_height, &bar)) {
		int reserved = bar.height + gap_inner;
		top += reserved;
		height -= reserved;
	}
	return (struct wlr_box){
		.x = area.x + gap_outer,
		.y = top,
		.width = area.width - 2 * gap_outer,
		.height = height,
	};
}

int sweets_tabbed_segment_index(struct wlr_box bar, int count, double lx) {
	if (count <= 1 || bar.width <= 0) {
		return 0;
	}
	int seg_w = bar.width / count;
	if (seg_w <= 0) {
		return 0;
	}
	int index = (int)((lx - (double)bar.x) / seg_w);
	if (index < 0) {
		return 0;
	}
	if (index >= count) {
		return count - 1;
	}
	return index;
}
