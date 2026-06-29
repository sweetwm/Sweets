#include <wlr/util/edges.h>

#include "layout/resize.h"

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

static double clamp_master(double percent) {
	if (percent < SWEETS_KEYBOARD_MASTER_MIN) {
		return SWEETS_KEYBOARD_MASTER_MIN;
	}
	if (percent > SWEETS_KEYBOARD_MASTER_MAX) {
		return SWEETS_KEYBOARD_MASTER_MAX;
	}
	return percent;
}

struct sweets_dwindle_drag sweets_resize_dwindle(int idx, int count,
	uint32_t edges, double start_master, double start_secondary, int dx,
	int dy, int width_span, int height_span) {
	struct sweets_dwindle_drag out = {0};

	bool hit_master =
		count >= 2 &&
		((idx == 0 && (edges & WLR_EDGE_RIGHT)) ||
			((idx == 1 || idx == 2) && (edges & WLR_EDGE_LEFT)));
	bool hit_secondary =
		count >= 3 &&
		((idx == 1 && (edges & WLR_EDGE_BOTTOM)) ||
			((idx == 2 || idx == 3) && (edges & WLR_EDGE_TOP)));

	if (hit_master && width_span > 0) {
		out.master = true;
		out.master_pct = clamp_master(
			start_master + (double)dx * 100.0 / width_span);
	}
	if (hit_secondary && height_span > 0) {
		out.secondary = true;
		out.secondary_pct = clamp_master(
			start_secondary + (double)dy * 100.0 / height_span);
	}
	return out;
}
