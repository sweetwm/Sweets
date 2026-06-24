#ifndef SWEETS_WORKSPACE_SCRATCHPAD_H
#define SWEETS_WORKSPACE_SCRATCHPAD_H

struct sweets_compositor;

// Hide the focused view in the scratchpad pool
void sweets_scratchpad_move_focused(struct sweets_compositor *compositor);

// Show the next hidden scratchpad view, or hide the visible one
void sweets_scratchpad_toggle(struct sweets_compositor *compositor);

#endif
