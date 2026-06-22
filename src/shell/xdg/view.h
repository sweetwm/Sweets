#ifndef SWEETS_XDG_VIEW_H
#define SWEETS_XDG_VIEW_H

struct sweets_compositor;
struct wlr_xdg_toplevel;

void sweets_xdg_view_create(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel);

#endif
