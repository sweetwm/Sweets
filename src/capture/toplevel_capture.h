#ifndef SWEETS_CAPTURE_TOPLEVEL_CAPTURE_H
#define SWEETS_CAPTURE_TOPLEVEL_CAPTURE_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;

// Per-window image capture (ext-foreign-toplevel-image-capture): lets clients
// capture a single toplevel for window-only screen sharing
bool sweets_toplevel_capture_init(struct sweets_compositor *compositor);

// Tear down a view's capture mirror scene and source; safe to call when unset
void sweets_view_capture_finish(struct sweets_view *view);

#endif
