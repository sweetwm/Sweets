#ifndef SWEETS_XWAYLAND_VIEW_H
#define SWEETS_XWAYLAND_VIEW_H

struct sweets_compositor;
struct wlr_xwayland_surface;

// Adopt a managed (non override-redirect) X11 surface as a view
void sweets_xwayland_view_create(struct sweets_compositor *compositor,
	struct wlr_xwayland_surface *xsurface);

#endif
