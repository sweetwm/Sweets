#ifndef SWEETS_LAYER_SHELL_H
#define SWEETS_LAYER_SHELL_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;

// Create the layer-shell global and listen for new layer surfaces
bool sweets_layer_shell_init(struct sweets_compositor *compositor);

// Stop listening for new layer surfaces
void sweets_layer_shell_finish(struct sweets_compositor *compositor);

// Recompute usable_area from mapped layer surfaces and reposition them. Call
// on layer-surface map/unmap/commit/destroy and output changes; re-tile is
// separate
void sweets_layer_arrange(struct sweets_output *output);

// Close every layer surface on an output (used when the output is removed)
void sweets_layer_close_output(struct sweets_output *output);

#endif
