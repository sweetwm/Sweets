#ifndef SWEETS_VIEW_H
#define SWEETS_VIEW_H

#include <wayland-server-core.h>

struct sweets_server;
struct wlr_surface;
struct wlr_xdg_toplevel;

// A mapped XDG toplevel window. The server keeps these in a focus-ordered list
// (front = most recently focused).
struct sweets_view {
	struct wl_list link; // sweets_server.views
	struct sweets_server *server;
	struct wlr_xdg_toplevel *xdg_toplevel;
	struct wlr_scene_tree *scene_tree;

	struct wl_listener map;
	struct wl_listener unmap;
	struct wl_listener commit;
	struct wl_listener destroy;
};

// Adopt a freshly created toplevel: build its scene tree and wire lifecycle.
void sweets_view_create(
	struct sweets_server *server, struct wlr_xdg_toplevel *xdg_toplevel);

// Raise a view, move it to the front of the focus list, activate it, and give
// it keyboard focus. NULL is a safe no-op.
void sweets_view_focus(struct sweets_view *view);

// Find the topmost view whose surface sits at the given layout coordinates.
// Returns the view (or NULL) and, when found, the precise surface plus its
// surface-local coordinates.
struct sweets_view *sweets_view_at(struct sweets_server *server, double lx,
	double ly, struct wlr_surface **surface, double *sx, double *sy);

#endif
