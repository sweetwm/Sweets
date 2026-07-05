#ifndef SWEETS_LAYOUT_REGISTRY_H
#define SWEETS_LAYOUT_REGISTRY_H

#include <stdbool.h>
#include <stddef.h>

struct sweets_arrange_ctx;

enum sweets_layout_kind {
	SWEETS_LAYOUT_TILE,
	SWEETS_LAYOUT_MONOCLE,
	SWEETS_LAYOUT_DWINDLE,
	SWEETS_LAYOUT_CENTERED_MASTER,
	SWEETS_LAYOUT_GRID,
	SWEETS_LAYOUT_COLUMNS,
	SWEETS_LAYOUT_DECK,
	SWEETS_LAYOUT_TABBED,
};

// Where the master area sits; the stack fills the rest
enum sweets_master_position {
	SWEETS_MASTER_LEFT,
	SWEETS_MASTER_RIGHT,
	SWEETS_MASTER_TOP,
	SWEETS_MASTER_BOTTOM,
};

typedef void (*sweets_layout_arrange_fn)(struct sweets_arrange_ctx *ctx);

sweets_layout_arrange_fn sweets_layout_get_arrange(
	enum sweets_layout_kind kind);

const char *sweets_layout_kind_name(enum sweets_layout_kind kind);

bool sweets_layout_kind_from_name(
	const char *name, enum sweets_layout_kind *out);

enum sweets_layout_kind sweets_layout_kind_next(enum sweets_layout_kind kind);

// Full registry order
size_t sweets_layout_kinds_all(const enum sweets_layout_kind **out);

enum sweets_layout_kind sweets_layout_kind_cycle_in(
	const enum sweets_layout_kind *list, size_t len,
	enum sweets_layout_kind current, int dir);

const char *sweets_master_position_name(enum sweets_master_position pos);

bool sweets_master_position_from_name(
	const char *name, enum sweets_master_position *out);

enum sweets_master_position sweets_master_position_next(
	enum sweets_master_position pos);

enum sweets_master_position sweets_master_position_toggle_axis(
	enum sweets_master_position pos);

void sweets_master_position_axes(enum sweets_master_position pos,
	bool *horizontal_split, bool *master_low);

#endif
