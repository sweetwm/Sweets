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
};

static const size_t layout_count =
	sizeof(layout_names) / sizeof(layout_names[0]);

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
