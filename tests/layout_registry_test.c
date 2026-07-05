#include <assert.h>
#include <string.h>

#include "layout/registry.h"

static void test_name_round_trip(void) {
	enum sweets_layout_kind kind;
	assert(sweets_layout_kind_from_name("tile", &kind));
	assert(kind == SWEETS_LAYOUT_TILE);
	assert(sweets_layout_kind_from_name("monocle", &kind));
	assert(kind == SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_kind_from_name("dwindle", &kind));
	assert(kind == SWEETS_LAYOUT_DWINDLE);
	assert(sweets_layout_kind_from_name("centered", &kind));
	assert(kind == SWEETS_LAYOUT_CENTERED_MASTER);
	assert(sweets_layout_kind_from_name("grid", &kind));
	assert(kind == SWEETS_LAYOUT_GRID);
	assert(sweets_layout_kind_from_name("columns", &kind));
	assert(kind == SWEETS_LAYOUT_COLUMNS);
	assert(sweets_layout_kind_from_name("deck", &kind));
	assert(kind == SWEETS_LAYOUT_DECK);
	assert(sweets_layout_kind_from_name("tabbed", &kind));
	assert(kind == SWEETS_LAYOUT_TABBED);

	// Names are case-insensitive
	assert(sweets_layout_kind_from_name("MONOCLE", &kind));
	assert(kind == SWEETS_LAYOUT_MONOCLE);

	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_TILE), "tile") ==
		0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_MONOCLE),
		       "monocle") == 0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_DWINDLE),
		       "dwindle") == 0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_CENTERED_MASTER),
		       "centered") == 0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_GRID), "grid") ==
		0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_COLUMNS),
		       "columns") == 0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_DECK), "deck") ==
		0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_TABBED),
		       "tabbed") == 0);
}

static void test_unknown_name_rejected(void) {
	enum sweets_layout_kind kind = SWEETS_LAYOUT_TILE;
	assert(!sweets_layout_kind_from_name("spiral", &kind));
	assert(!sweets_layout_kind_from_name("floating", &kind));
	assert(!sweets_layout_kind_from_name(NULL, &kind));
	// Output is left untouched on failure
	assert(kind == SWEETS_LAYOUT_TILE);
}

static void test_cycle_wraps(void) {
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_TILE) ==
		SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_MONOCLE) ==
		SWEETS_LAYOUT_DWINDLE);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_DWINDLE) ==
		SWEETS_LAYOUT_CENTERED_MASTER);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_CENTERED_MASTER) ==
		SWEETS_LAYOUT_GRID);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_GRID) ==
		SWEETS_LAYOUT_COLUMNS);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_COLUMNS) ==
		SWEETS_LAYOUT_DECK);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_DECK) ==
		SWEETS_LAYOUT_TABBED);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_TABBED) ==
		SWEETS_LAYOUT_TILE);
}

static void test_kinds_all_matches_registry_order(void) {
	const enum sweets_layout_kind *kinds;
	size_t len = sweets_layout_kinds_all(&kinds);
	assert(len == 8);
	assert(kinds[0] == SWEETS_LAYOUT_TILE);
	assert(kinds[1] == SWEETS_LAYOUT_MONOCLE);
	assert(kinds[7] == SWEETS_LAYOUT_TABBED);
}

static void test_cycle_in_custom_order(void) {
	const enum sweets_layout_kind list[] = {
		SWEETS_LAYOUT_TILE,
		SWEETS_LAYOUT_DWINDLE,
		SWEETS_LAYOUT_MONOCLE,
	};
	size_t len = sizeof(list) / sizeof(list[0]);

	// Forward wraps through the given order, not the registry order
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_TILE, 1) ==
		SWEETS_LAYOUT_DWINDLE);
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_DWINDLE,
		       1) == SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_MONOCLE,
		       1) == SWEETS_LAYOUT_TILE);

	// Backward wraps the other way
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_TILE, -1) ==
		SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_DWINDLE,
		       -1) == SWEETS_LAYOUT_TILE);
}

static void test_cycle_in_excluded_current(void) {
	const enum sweets_layout_kind list[] = {
		SWEETS_LAYOUT_TILE,
		SWEETS_LAYOUT_MONOCLE,
	};
	size_t len = sizeof(list) / sizeof(list[0]);
	// A current layout absent from the list resolves to a list endpoint
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_GRID, 1) ==
		SWEETS_LAYOUT_TILE);
	assert(sweets_layout_kind_cycle_in(list, len, SWEETS_LAYOUT_GRID, -1) ==
		SWEETS_LAYOUT_MONOCLE);
}

static void test_cycle_in_single_entry(void) {
	const enum sweets_layout_kind list[] = {SWEETS_LAYOUT_MONOCLE};
	// A one-entry list always resolves to that entry
	assert(sweets_layout_kind_cycle_in(list, 1, SWEETS_LAYOUT_MONOCLE, 1) ==
		SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_kind_cycle_in(list, 1, SWEETS_LAYOUT_TILE, -1) ==
		SWEETS_LAYOUT_MONOCLE);
}

static void test_master_position_round_trip(void) {
	enum sweets_master_position pos;
	assert(sweets_master_position_from_name("left", &pos));
	assert(pos == SWEETS_MASTER_LEFT);
	assert(sweets_master_position_from_name("RIGHT", &pos));
	assert(pos == SWEETS_MASTER_RIGHT);
	assert(sweets_master_position_from_name("top", &pos));
	assert(pos == SWEETS_MASTER_TOP);
	assert(sweets_master_position_from_name("bottom", &pos));
	assert(pos == SWEETS_MASTER_BOTTOM);

	assert(strcmp(sweets_master_position_name(SWEETS_MASTER_LEFT),
		       "left") == 0);
	assert(strcmp(sweets_master_position_name(SWEETS_MASTER_BOTTOM),
		       "bottom") == 0);

	pos = SWEETS_MASTER_LEFT;
	assert(!sweets_master_position_from_name("middle", &pos));
	assert(!sweets_master_position_from_name(NULL, &pos));
	assert(pos == SWEETS_MASTER_LEFT);
}

static void test_master_position_cycle_wraps(void) {
	assert(sweets_master_position_next(SWEETS_MASTER_LEFT) ==
		SWEETS_MASTER_RIGHT);
	assert(sweets_master_position_next(SWEETS_MASTER_RIGHT) ==
		SWEETS_MASTER_TOP);
	assert(sweets_master_position_next(SWEETS_MASTER_TOP) ==
		SWEETS_MASTER_BOTTOM);
	assert(sweets_master_position_next(SWEETS_MASTER_BOTTOM) ==
		SWEETS_MASTER_LEFT);
}

static void test_master_position_toggle_axis(void) {
	assert(sweets_master_position_toggle_axis(SWEETS_MASTER_LEFT) ==
		SWEETS_MASTER_TOP);
	assert(sweets_master_position_toggle_axis(SWEETS_MASTER_RIGHT) ==
		SWEETS_MASTER_TOP);
	assert(sweets_master_position_toggle_axis(SWEETS_MASTER_TOP) ==
		SWEETS_MASTER_LEFT);
	assert(sweets_master_position_toggle_axis(SWEETS_MASTER_BOTTOM) ==
		SWEETS_MASTER_LEFT);
}

static void test_master_position_axes(void) {
	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		SWEETS_MASTER_LEFT, &horizontal, &master_low);
	assert(horizontal && master_low);
	sweets_master_position_axes(
		SWEETS_MASTER_RIGHT, &horizontal, &master_low);
	assert(horizontal && !master_low);
	sweets_master_position_axes(
		SWEETS_MASTER_TOP, &horizontal, &master_low);
	assert(!horizontal && master_low);
	sweets_master_position_axes(
		SWEETS_MASTER_BOTTOM, &horizontal, &master_low);
	assert(!horizontal && !master_low);
}

int main(void) {
	test_name_round_trip();
	test_unknown_name_rejected();
	test_cycle_wraps();
	test_kinds_all_matches_registry_order();
	test_cycle_in_custom_order();
	test_cycle_in_excluded_current();
	test_cycle_in_single_entry();
	test_master_position_round_trip();
	test_master_position_cycle_wraps();
	test_master_position_toggle_axis();
	test_master_position_axes();
	return 0;
}
