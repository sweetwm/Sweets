#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

struct sweets_server;
struct sweets_view;

// Re-tile all non-floating views on every output
void sweets_layout_arrange(struct sweets_server *server);

// Flip a view between tiled and floating, then re-arrange
void sweets_view_toggle_floating(struct sweets_view *view);

// Mark a view floating in place (no move), then re-tile. No-op if floating
void sweets_view_float_in_place(struct sweets_view *view);

#endif
