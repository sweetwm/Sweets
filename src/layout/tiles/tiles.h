#ifndef SWEETS_LAYOUT_TILES_H
#define SWEETS_LAYOUT_TILES_H

struct sweets_arrange_ctx;

void sweets_layout_centered_master_arrange(struct sweets_arrange_ctx *ctx);
void sweets_layout_columns_arrange(struct sweets_arrange_ctx *ctx);
void sweets_layout_deck_arrange(struct sweets_arrange_ctx *ctx);
void sweets_layout_dwindle_arrange(struct sweets_arrange_ctx *ctx);
void sweets_layout_grid_arrange(struct sweets_arrange_ctx *ctx);
void sweets_layout_monocle_arrange(struct sweets_arrange_ctx *ctx);
void sweets_layout_tile_arrange(struct sweets_arrange_ctx *ctx);

#endif
