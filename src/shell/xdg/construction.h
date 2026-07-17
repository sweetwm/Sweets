#ifndef SWEETS_XDG_CONSTRUCTION_H
#define SWEETS_XDG_CONSTRUCTION_H

#include <stdbool.h>
#include <wayland-server-core.h>

struct sweets_compositor;
struct sweets_view;
struct sweets_view_impl;
struct wlr_xdg_toplevel;

struct sweets_xdg_view_events {
	void (*created)(struct sweets_view *view);
	wl_notify_func_t map;
	wl_notify_func_t unmap;
	wl_notify_func_t commit;
	wl_notify_func_t destroy;
	wl_notify_func_t new_popup;
	wl_notify_func_t request_move;
	wl_notify_func_t request_resize;
	wl_notify_func_t request_fullscreen;
};

bool sweets_xdg_view_construct(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel,
	const struct sweets_view_impl *impl,
	const struct sweets_xdg_view_events *events);

#endif
