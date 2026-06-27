#ifndef SWEETS_LAYOUT_REGISTRY_H
#define SWEETS_LAYOUT_REGISTRY_H

struct sweets_arrange_ctx;

enum sweets_layout_kind {
	SWEETS_LAYOUT_TILE,
};

typedef void (*sweets_layout_arrange_fn)(struct sweets_arrange_ctx *ctx);

sweets_layout_arrange_fn sweets_layout_get_arrange(
	enum sweets_layout_kind kind);

#endif
