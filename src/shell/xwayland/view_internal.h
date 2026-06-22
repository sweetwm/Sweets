#ifndef SWEETS_XWAYLAND_VIEW_INTERNAL_H
#define SWEETS_XWAYLAND_VIEW_INTERNAL_H

#include <wayland-server-core.h>

#include "shell/view/view.h"

struct wlr_xwayland_surface;

// Derived view: base is the first member so impl ops recover it with
// wl_container_of. Shared between the lifecycle (view.c) and the operations
// table (view_ops.c)
struct sweets_xwayland_view {
	struct sweets_view base;
	struct wlr_xwayland_surface *xsurface;
	bool mapped;

	struct wl_listener associate;
	struct wl_listener dissociate;
	struct wl_listener destroy;
	struct wl_listener request_configure;
	struct wl_listener request_activate;
	struct wl_listener request_fullscreen;
	struct wl_listener request_maximize;
	struct wl_listener request_demands_attention;
	struct wl_listener set_hints;
	struct wl_listener set_decorations;
	struct wl_listener set_override_redirect;

	// wl_surface events, connected only between associate and dissociate
	struct wl_listener map;
	struct wl_listener unmap;
	struct wl_listener commit;
};

static inline struct sweets_xwayland_view *xwl_from_view(
	struct sweets_view *view) {
	struct sweets_xwayland_view *xwl = wl_container_of(view, xwl, base);
	return xwl;
}

// X11 view operations table, defined in view_ops.c
extern const struct sweets_view_impl sweets_xwayland_view_impl;

bool sweets_xwayland_view_wants_float(struct wlr_xwayland_surface *xs);
void sweets_xwayland_view_update_urgency(struct sweets_xwayland_view *xwl);
void sweets_xwayland_view_associate(struct sweets_xwayland_view *xwl);
void sweets_xwayland_view_map(struct sweets_xwayland_view *xwl);
void sweets_xwayland_view_unmap(struct sweets_xwayland_view *xwl);
void sweets_xwayland_view_destroy(struct sweets_xwayland_view *xwl);

void sweets_xwayland_view_handle_associate(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_dissociate(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_destroy(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_map(struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_unmap(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_commit(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_request_configure(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_request_activate(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_request_fullscreen(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_request_maximize(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_request_demands_attention(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_set_hints(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_set_decorations(
	struct wl_listener *listener, void *data);
void sweets_xwayland_view_handle_set_override_redirect(
	struct wl_listener *listener, void *data);

#endif
