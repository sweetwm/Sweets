#include "layout/registry.h"

#include <stddef.h>
#include <strings.h>

// Naming/order only; the arrange-fn dispatch lives in arrange.c so this stays
// free of layout/compositor dependencies and links into the config tests
struct layout_name {
	enum sweets_layout_kind kind;
	const char *name;
};

static const struct layout_name layout_names[] = {
	{SWEETS_LAYOUT_TILE, "tile"},
	{SWEETS_LAYOUT_MONOCLE, "monocle"},
	{SWEETS_LAYOUT_DWINDLE, "dwindle"},
	{SWEETS_LAYOUT_CENTERED_MASTER, "centered"},
	{SWEETS_LAYOUT_GRID, "grid"},
	{SWEETS_LAYOUT_COLUMNS, "columns"},
	{SWEETS_LAYOUT_DECK, "deck"},
	{SWEETS_LAYOUT_TABBED, "tabbed"},
};

static const size_t layout_count =
	sizeof(layout_names) / sizeof(layout_names[0]);

struct master_position_name {
	enum sweets_master_position pos;
	const char *name;
};

static const struct master_position_name master_position_names[] = {
	{SWEETS_MASTER_LEFT, "left"},
	{SWEETS_MASTER_RIGHT, "right"},
	{SWEETS_MASTER_TOP, "top"},
	{SWEETS_MASTER_BOTTOM, "bottom"},
};

static const size_t master_position_count =
	sizeof(master_position_names) / sizeof(master_position_names[0]);

const char *sweets_layout_kind_name(enum sweets_layout_kind kind) {
	for (size_t i = 0; i < layout_count; i++) {
		if (layout_names[i].kind == kind) {
			return layout_names[i].name;
		}
	}
	return layout_names[0].name;
}

bool sweets_layout_kind_from_name(
	const char *name, enum sweets_layout_kind *out) {
	if (name == NULL) {
		return false;
	}
	for (size_t i = 0; i < layout_count; i++) {
		if (strcasecmp(name, layout_names[i].name) == 0) {
			*out = layout_names[i].kind;
			return true;
		}
	}
	return false;
}

enum sweets_layout_kind sweets_layout_kind_next(enum sweets_layout_kind kind) {
	for (size_t i = 0; i < layout_count; i++) {
		if (layout_names[i].kind == kind) {
			return layout_names[(i + 1) % layout_count].kind;
		}
	}
	return layout_names[0].kind;
}

size_t sweets_layout_kinds_all(const enum sweets_layout_kind **out) {
	static enum sweets_layout_kind
		kinds[sizeof(layout_names) / sizeof(layout_names[0])];
	for (size_t i = 0; i < layout_count; i++) {
		kinds[i] = layout_names[i].kind;
	}
	*out = kinds;
	return layout_count;
}

enum sweets_layout_kind sweets_layout_kind_cycle_in(
	const enum sweets_layout_kind *list, size_t len,
	enum sweets_layout_kind current, int dir) {
	if (list == NULL || len == 0) {
		return current;
	}
	for (size_t i = 0; i < len; i++) {
		if (list[i] == current) {
			size_t next =
				dir < 0 ? (i + len - 1) % len : (i + 1) % len;
			return list[next];
		}
	}
	return dir < 0 ? list[len - 1] : list[0];
}

const char *sweets_master_position_name(enum sweets_master_position pos) {
	for (size_t i = 0; i < master_position_count; i++) {
		if (master_position_names[i].pos == pos) {
			return master_position_names[i].name;
		}
	}
	return master_position_names[0].name;
}

bool sweets_master_position_from_name(
	const char *name, enum sweets_master_position *out) {
	if (name == NULL) {
		return false;
	}
	for (size_t i = 0; i < master_position_count; i++) {
		if (strcasecmp(name, master_position_names[i].name) == 0) {
			*out = master_position_names[i].pos;
			return true;
		}
	}
	return false;
}

enum sweets_master_position sweets_master_position_next(
	enum sweets_master_position pos) {
	for (size_t i = 0; i < master_position_count; i++) {
		if (master_position_names[i].pos == pos) {
			return master_position_names[(i + 1) %
						     master_position_count]
				.pos;
		}
	}
	return master_position_names[0].pos;
}

void sweets_master_position_axes(enum sweets_master_position pos,
	bool *horizontal_split, bool *master_low) {
	*horizontal_split =
		pos == SWEETS_MASTER_LEFT || pos == SWEETS_MASTER_RIGHT;
	*master_low = pos == SWEETS_MASTER_LEFT || pos == SWEETS_MASTER_TOP;
}

enum sweets_master_position sweets_master_position_toggle_axis(
	enum sweets_master_position pos) {
	bool horizontal;
	bool master_low;
	sweets_master_position_axes(pos, &horizontal, &master_low);
	return horizontal ? SWEETS_MASTER_TOP : SWEETS_MASTER_LEFT;
}
