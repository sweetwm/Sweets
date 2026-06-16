#ifndef SWEETS_SCENE_BACKGROUND_H
#define SWEETS_SCENE_BACKGROUND_H

#include <stdbool.h>

struct sweets_compositor;

// Create the solid-color desktop background at the bottom of the scene
// Must run after the scene exists and before the layer trees are created
bool sweets_background_create(struct sweets_compositor *compositor);

// Resize and recolor the background to span the whole output layout
// Call on output add/remove and after config reload
void sweets_background_update(struct sweets_compositor *compositor);

#endif
