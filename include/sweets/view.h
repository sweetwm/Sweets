#ifndef SWEETS_VIEW_H
#define SWEETS_VIEW_H

#include <wayland-server-core.h>

struct sweets_server;
struct sweets_workspace;
struct wlr_surface;
struct wlr_xdg_toplevel;
struct wlr_scene_tree;
struct wlr_scene_rect;

// A mapped XDG toplevel window
struct sweets_view {
	struct wl_list link; // sweets_workspace.views
	struct sweets_server *server;
	struct sweets_workspace *workspace;
	struct wlr_xdg_toplevel *xdg_toplevel;

	// Scene layout
	struct wlr_scene_tree *scene_tree;
	struct wlr_scene_tree *surface_tree;
	struct wlr_scene_rect *border[4];

	bool floating; // skipped by the tiler; positioned freely and raised

	struct wl_listener map;
	struct wl_listener unmap;
	struct wl_listener commit;
	struct wl_listener destroy;
	struct wl_listener request_move;
	struct wl_listener request_resize;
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

// The view that currently holds keyboard focus, or NULL
struct sweets_view *sweets_view_focused(struct sweets_server *server);

// Move keyboard focus to the next (dir > 0) or previous (dir < 0) view in the
// list, wrapping around. No-op with fewer than two views
void sweets_view_cycle_focus(struct sweets_server *server, int dir);

// Ask the view's client to close
void sweets_view_close(struct sweets_view *view);

#endif
