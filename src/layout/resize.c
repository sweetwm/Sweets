#include <wlr/util/edges.h>

#include "sweets/resize.h"

struct wlr_box sweets_resize_box(
	struct wlr_box start, uint32_t edges, int dx, int dy, int min) {
	struct wlr_box box = start;

	if (edges & WLR_EDGE_LEFT) {
		box.x = start.x + dx;
		box.width = start.width - dx;
		if (box.width < min) {
			box.width = min;
			box.x = start.x + start.width - min;
		}
	} else if (edges & WLR_EDGE_RIGHT) {
		box.width = start.width + dx;
		if (box.width < min) {
			box.width = min;
		}
	}

	if (edges & WLR_EDGE_TOP) {
		box.y = start.y + dy;
		box.height = start.height - dy;
		if (box.height < min) {
			box.height = min;
			box.y = start.y + start.height - min;
		}
	} else if (edges & WLR_EDGE_BOTTOM) {
		box.height = start.height + dy;
		if (box.height < min) {
			box.height = min;
		}
	}

	return box;
}
