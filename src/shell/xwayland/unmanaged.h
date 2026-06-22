#ifndef SWEETS_XWAYLAND_UNMANAGED_H
#define SWEETS_XWAYLAND_UNMANAGED_H

#include <stdbool.h>

struct sweets_compositor;
struct wlr_xwayland_surface;

void sweets_xwayland_unmanaged_create(struct sweets_compositor *compositor,
	struct wlr_xwayland_surface *xsurface, bool mapped);

#endif
