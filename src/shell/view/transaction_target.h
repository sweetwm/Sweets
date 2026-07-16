#ifndef SWEETS_TRANSACTION_TARGET_H
#define SWEETS_TRANSACTION_TARGET_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_view;
struct sweets_compositor;

// Accept matching or newer serials across uint32 wraparound
static inline bool sweets_txn_serial_reached(
	uint32_t current, uint32_t target) {
	uint32_t distance = current - target;
	return distance < UINT32_MAX / 2;
}

static inline bool sweets_txn_xdg_commit_covers(uint32_t current_serial,
	uint32_t target_serial, int geometry_x, int geometry_y,
	int geometry_width, int geometry_height, int surface_width,
	int surface_height, int target_width, int target_height,
	bool require_serial) {
	bool geometry_covers = geometry_width >= target_width &&
			       geometry_height >= target_height;
	// A nonzero XDG inset is transparent CSD/shadow space, not content
	bool surface_covers = geometry_x == 0 && geometry_y == 0 &&
			      surface_width >= target_width &&
			      surface_height >= target_height;
	return (!require_serial || sweets_txn_serial_reached(
					   current_serial, target_serial)) &&
	       (geometry_covers || surface_covers);
}

bool sweets_txn_needs_resize(struct sweets_view *view);
bool sweets_txn_target_differs(
	struct sweets_view *view, int x, int y, int w, int h);
bool sweets_txn_target_reached(struct sweets_view *view);
void sweets_txn_log_view_target(struct sweets_view *view, const char *event);
void sweets_txn_log_waiting_targets(
	struct sweets_compositor *compositor, const char *event);

#endif
