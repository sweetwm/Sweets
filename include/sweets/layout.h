#ifndef SWEETS_LAYOUT_H
#define SWEETS_LAYOUT_H

struct sweets_server;
struct sweets_view;

// Re-tile all non-floating views on the primary output using the current
// layout
void sweets_layout_arrange(struct sweets_server *server);

// Flip a view between tiled and floating, then re-arrange
void sweets_view_toggle_floating(struct sweets_view *view);

#endif
