#include "layout/registry.h"

#include <stddef.h>

#include "layout/tile.h"

struct layout_desc {
	enum sweets_layout_kind kind;
	sweets_layout_arrange_fn arrange;
};

static const struct layout_desc layouts[] = {
	{SWEETS_LAYOUT_TILE, sweets_layout_tile_arrange},
};

sweets_layout_arrange_fn sweets_layout_get_arrange(
	enum sweets_layout_kind kind) {
	for (size_t i = 0; i < sizeof(layouts) / sizeof(layouts[0]); i++) {
		if (layouts[i].kind == kind) {
			return layouts[i].arrange;
		}
	}
	return sweets_layout_tile_arrange;
}
