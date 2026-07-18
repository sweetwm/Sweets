#ifndef SWEETS_COMPOSITOR_SETUP_H
#define SWEETS_COMPOSITOR_SETUP_H

#include <stdbool.h>

struct sweets_compositor;

// --- protocol globals ---

bool sweets_compositor_globals_init(struct sweets_compositor *compositor);

// --- scene graph ---

bool sweets_compositor_scene_init(struct sweets_compositor *compositor);

// --- security context ---

bool sweets_security_context_init(struct sweets_compositor *compositor);

#endif
