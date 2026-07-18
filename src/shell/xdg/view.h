#ifndef SWEETS_XDG_VIEW_H
#define SWEETS_XDG_VIEW_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;
struct wlr_xdg_toplevel;

bool sweets_xdg_view_create(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel);

struct sweets_view *sweets_xdg_view_from_toplevel(
	struct wlr_xdg_toplevel *toplevel);

#endif
