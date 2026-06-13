#ifndef SWEETS_LAYER_SHELL_H
#define SWEETS_LAYER_SHELL_H

#include <stdbool.h>

struct sweets_server;
struct sweets_output;

// Create the layer-shell global and listen for new layer surfaces
bool sweets_layer_shell_init(struct sweets_server *server);

// Stop listening for new layer surfaces
void sweets_layer_shell_finish(struct sweets_server *server);

// Recompute the output's usable area from its mapped layer surfaces and
// (re)position them. Call on layer-surface map/unmap/commit/destroy and on
// output add/mode changes. Callers re-tile separately via
// sweets_layout_arrange
void sweets_layer_arrange(struct sweets_output *output);

// Close every layer surface on an output (used when the output is removed)
void sweets_layer_close_output(struct sweets_output *output);

#endif
