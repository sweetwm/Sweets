#include <assert.h>
#include <string.h>

#include "layout/registry.h"

static void test_name_round_trip(void) {
	enum sweets_layout_kind kind;
	assert(sweets_layout_kind_from_name("tile", &kind));
	assert(kind == SWEETS_LAYOUT_TILE);
	assert(sweets_layout_kind_from_name("monocle", &kind));
	assert(kind == SWEETS_LAYOUT_MONOCLE);

	// Names are case-insensitive
	assert(sweets_layout_kind_from_name("MONOCLE", &kind));
	assert(kind == SWEETS_LAYOUT_MONOCLE);

	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_TILE), "tile") ==
		0);
	assert(strcmp(sweets_layout_kind_name(SWEETS_LAYOUT_MONOCLE),
		       "monocle") == 0);
}

static void test_unknown_name_rejected(void) {
	enum sweets_layout_kind kind = SWEETS_LAYOUT_TILE;
	assert(!sweets_layout_kind_from_name("spiral", &kind));
	assert(!sweets_layout_kind_from_name(NULL, &kind));
	// Output is left untouched on failure
	assert(kind == SWEETS_LAYOUT_TILE);
}

static void test_cycle_wraps(void) {
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_TILE) ==
		SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_kind_next(SWEETS_LAYOUT_MONOCLE) ==
		SWEETS_LAYOUT_TILE);
}

int main(void) {
	test_name_round_trip();
	test_unknown_name_rejected();
	test_cycle_wraps();
	return 0;
}
