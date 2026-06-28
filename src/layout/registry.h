#ifndef SWEETS_LAYOUT_REGISTRY_H
#define SWEETS_LAYOUT_REGISTRY_H

#include <stdbool.h>

struct sweets_arrange_ctx;

enum sweets_layout_kind {
	SWEETS_LAYOUT_TILE,
	SWEETS_LAYOUT_MONOCLE,
};

typedef void (*sweets_layout_arrange_fn)(struct sweets_arrange_ctx *ctx);

sweets_layout_arrange_fn sweets_layout_get_arrange(
	enum sweets_layout_kind kind);

const char *sweets_layout_kind_name(enum sweets_layout_kind kind);

bool sweets_layout_kind_from_name(
	const char *name, enum sweets_layout_kind *out);

enum sweets_layout_kind sweets_layout_kind_next(enum sweets_layout_kind kind);

#endif
