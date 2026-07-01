#include <wlr/util/edges.h>

#include "layout/resize/resize.h"

#define SWEETS_KEYBOARD_MASTER_STEP 5.0
#define SWEETS_KEYBOARD_MASTER_MIN 10.0
#define SWEETS_KEYBOARD_MASTER_MAX 90.0
#define SWEETS_KEYBOARD_STACK_STEP 0.1
#define SWEETS_KEYBOARD_STACK_MIN 0.1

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

double sweets_resize_master_percent(
	double percent, bool focused_master, bool grow) {
	double delta = focused_master == grow ? SWEETS_KEYBOARD_MASTER_STEP
					      : -SWEETS_KEYBOARD_MASTER_STEP;
	double next = percent + delta;
	if (next < SWEETS_KEYBOARD_MASTER_MIN) {
		return SWEETS_KEYBOARD_MASTER_MIN;
	}
	if (next > SWEETS_KEYBOARD_MASTER_MAX) {
		return SWEETS_KEYBOARD_MASTER_MAX;
	}
	return next;
}

bool sweets_resize_stack_pair(
	double *self_weight, double *neighbor_weight, bool grow) {
	if (self_weight == NULL || neighbor_weight == NULL) {
		return false;
	}
	double *donor = grow ? neighbor_weight : self_weight;
	double *recipient = grow ? self_weight : neighbor_weight;
	double transfer = *donor - SWEETS_KEYBOARD_STACK_MIN;
	if (transfer <= 0.0) {
		return false;
	}
	if (transfer > SWEETS_KEYBOARD_STACK_STEP) {
		transfer = SWEETS_KEYBOARD_STACK_STEP;
	}
	*donor -= transfer;
	*recipient += transfer;
	return true;
}

int sweets_resize_split_delta(
	bool horizontal, bool master_low, int dx, int dy) {
	int delta = horizontal ? dx : dy;
	return master_low ? delta : -delta;
}

int sweets_resize_stack_delta(bool stack_horizontal, int dx, int dy) {
	return stack_horizontal ? dx : dy;
}

int sweets_resize_centered_delta(
	bool is_master, bool right_column, int count, uint32_t edges, int dx) {
	int gain = count == 2 ? 1 : 2;
	if (is_master) {
		if (edges & WLR_EDGE_RIGHT) {
			return gain * dx;
		}
		// count==2 master is left-aligned: its left side is the screen
		// edge
		if ((edges & WLR_EDGE_LEFT) && count >= 3) {
			return -gain * dx;
		}
		return 0;
	}
	// A stack window only drives the split via the edge facing the master
	if (right_column && (edges & WLR_EDGE_LEFT)) {
		return gain * dx;
	}
	if (!right_column && (edges & WLR_EDGE_RIGHT)) {
		return -gain * dx;
	}
	return 0;
}

int sweets_resize_centered_stack_neighbor(int idx, int count, uint32_t edges) {
	if (idx < 1 || count < 3) {
		return -1; // master, or no side columns deep enough to stack
	}
	int target;
	if (edges & WLR_EDGE_TOP) {
		target = idx - 2; // window above in the same column
	} else if (edges & WLR_EDGE_BOTTOM) {
		target = idx + 2; // window below in the same column
	} else {
		return -1;
	}
	// target<1 would be the master; out of range means no neighbor
	return (target < 1 || target >= count) ? -1 : target;
}

struct sweets_dwindle_targets sweets_dwindle_drag_targets(
	int idx, int count, uint32_t edges) {
	struct sweets_dwindle_targets t = {.vertical = -1, .horizontal = -1};
	if (idx < 0 || idx >= count) {
		return t;
	}
	int last = count - 1;

	if ((edges & WLR_EDGE_RIGHT) && idx % 2 == 0 && idx < last) {
		t.vertical = idx;
	} else if (edges & WLR_EDGE_LEFT) {
		int j = idx % 2 == 0 ? idx - 2 : idx - 1;
		if (j >= 0) {
			t.vertical = j;
		}
	}

	if ((edges & WLR_EDGE_BOTTOM) && idx % 2 == 1 && idx < last) {
		t.horizontal = idx;
	} else if (edges & WLR_EDGE_TOP) {
		int j = idx % 2 == 1 ? idx - 2 : idx - 1;
		if (j >= 0) {
			t.horizontal = j;
		}
	}
	return t;
}

int sweets_dwindle_split_span(int area_w, int area_h, int outer, int inner,
	const double *ratios, int splits, int split) {
	if (split < 0 || split >= splits) {
		return 0;
	}
	int w = area_w - 2 * outer;
	int h = area_h - 2 * outer;
	// Replay the recursion: even splits cut width, odd cut height
	for (int j = 0; j < split; j++) {
		if (j % 2 == 0) {
			int avail = w - inner;
			w -= (int)(avail * ratios[j] / 100.0) + inner;
		} else {
			int avail = h - inner;
			h -= (int)(avail * ratios[j] / 100.0) + inner;
		}
	}
	return (split % 2 == 0 ? w : h) - inner;
}

struct sweets_dwindle_kbd_target sweets_dwindle_kbd_target(
	int idx, int count, bool vertical_resize) {
	struct sweets_dwindle_kbd_target out = {
		.split = -1, .grow_raises = false};
	if (idx < 0 || idx >= count) {
		return out;
	}
	int parity = vertical_resize ? 1 : 0;
	if (idx % 2 == parity && idx < count - 1) {
		out.split = idx;
		out.grow_raises = true;
		return out;
	}
	int j = idx % 2 == parity ? idx - 2 : idx - 1;
	if (j >= 0) {
		out.split = j;
		out.grow_raises = false;
	}
	return out;
}

void sweets_resize_grid_dims(int count, int *cols, int *rows) {
	int c = 1;
	while (c * c < count) {
		c++;
	}
	*cols = c;
	*rows = count > 0 ? (count + c - 1) / c : 0;
}

int sweets_resize_grid_row_items(int row, int cols, int rows, int count) {
	return (row == rows - 1) ? count - cols * (rows - 1) : cols;
}

int sweets_resize_grid_col_neighbor(
	int idx, int count, uint32_t edges, int *sign) {
	if (idx < 0 || idx >= count) {
		return -1;
	}
	int cols;
	int rows;
	sweets_resize_grid_dims(count, &cols, &rows);
	int row = idx / cols;
	int col = idx % cols;
	int row_items = sweets_resize_grid_row_items(row, cols, rows, count);
	if ((edges & WLR_EDGE_RIGHT) && col < row_items - 1) {
		*sign = 1;
		return idx + 1;
	}
	if ((edges & WLR_EDGE_LEFT) && col > 0) {
		*sign = -1;
		return idx - 1;
	}
	return -1;
}

int sweets_resize_grid_row_neighbor(
	int idx, int count, uint32_t edges, int *sign) {
	if (idx < 0 || idx >= count) {
		return -1;
	}
	int cols;
	int rows;
	sweets_resize_grid_dims(count, &cols, &rows);
	int row = idx / cols;
	if ((edges & WLR_EDGE_BOTTOM) && row < rows - 1) {
		*sign = 1;
		return row + 1;
	}
	if ((edges & WLR_EDGE_TOP) && row > 0) {
		*sign = -1;
		return row - 1;
	}
	return -1;
}

bool sweets_resize_grid_pair(double pixels, int sign, int span, double total,
	double start_self, double start_other, double min, double *self_out,
	double *other_out) {
	if (span < 1 || total <= 0.0) {
		return false;
	}
	double dw = pixels * sign * total / span;
	double pair = start_self + start_other;
	double self = start_self + dw;
	if (self < min) {
		self = min;
	}
	if (self > pair - min) {
		self = pair - min;
	}
	*self_out = self;
	*other_out = pair - self;
	return true;
}
