#ifndef SWEETS_XWAYLAND_SERVER_H
#define SWEETS_XWAYLAND_SERVER_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_xwayland_init(struct sweets_compositor *compositor);

void sweets_xwayland_finish(struct sweets_compositor *compositor);

// Flush queued X11 protocol messages immediately (FocusOut race mitigation)
void sweets_xwayland_flush(struct sweets_compositor *compositor);

#endif
