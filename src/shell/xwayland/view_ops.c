#include <wlr/util/box.h>
#include <wlr/util/edges.h>
#include <wlr/xwayland.h>

#include "shell/view/view.h"
#include "shell/xwayland/server.h"
#include "shell/xwayland/view_internal.h"

// The sweets_view_impl table for X11 windows. Lifecycle lives in view.c

static void xwl_get_geometry(struct sweets_view *view, struct wlr_box *geo) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	// X surfaces have no CSD inset; the whole surface is content
	geo->x = 0;
	geo->y = 0;
	geo->width = xs->width;
	geo->height = xs->height;
}

static const char *xwl_get_app_id(struct sweets_view *view) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	// WM_CLASS instance is the lowercase app identifier
	return xs->instance != NULL ? xs->instance : xs->class;
}

static const char *xwl_get_title(struct sweets_view *view) {
	return xwl_from_view(view)->xsurface->title;
}

static void xwl_set_activated(struct sweets_view *view, bool activated) {
	wlr_xwayland_surface_activate(xwl_from_view(view)->xsurface, activated);
	// Push SetInputFocus now so Xwayland does not emit a stray FocusOut for
	// the just-activated window before our X11 messages land
	sweets_xwayland_flush(view->compositor);
}

// Keyboard-focus willingness from the ICCCM input model (see view.h)
static enum sweets_focus_intent xwl_focus_intent(struct sweets_view *view) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	switch (wlr_xwayland_surface_icccm_input_model(xs)) {
	case WLR_ICCCM_INPUT_MODEL_PASSIVE:
	case WLR_ICCCM_INPUT_MODEL_LOCAL:
		return SWEETS_FOCUS_ALWAYS;
	case WLR_ICCCM_INPUT_MODEL_GLOBAL:
		// Globally-active: assume normal/dialog windows want focus
		return wlr_xwayland_surface_has_window_type(
			       xs, WLR_XWAYLAND_NET_WM_WINDOW_TYPE_NORMAL) ||
				       wlr_xwayland_surface_has_window_type(xs,
					       WLR_XWAYLAND_NET_WM_WINDOW_TYPE_DIALOG)
			       ? SWEETS_FOCUS_LIKELY
			       : SWEETS_FOCUS_UNLIKELY;
	case WLR_ICCCM_INPUT_MODEL_NONE:
		return SWEETS_FOCUS_NEVER;
	}
	return SWEETS_FOCUS_ALWAYS;
}

static void xwl_set_fullscreen(struct sweets_view *view, bool fullscreen) {
	wlr_xwayland_surface_set_fullscreen(
		xwl_from_view(view)->xsurface, fullscreen);
}

static void xwl_set_tiled(struct sweets_view *view, uint32_t edges) {
	// X11 has no tiled state; maximized is the closest fit
	bool tiled = edges != WLR_EDGE_NONE;
	wlr_xwayland_surface_set_maximized(
		xwl_from_view(view)->xsurface, tiled, tiled);
}

static uint32_t xwl_configure(struct sweets_view *view, struct wlr_box box) {
	struct wlr_xwayland_surface *xs = xwl_from_view(view)->xsurface;
	// Immediate and position-carrying; no serial to return
	wlr_xwayland_surface_configure(xs, (int16_t)box.x, (int16_t)box.y,
		(uint16_t)box.width, (uint16_t)box.height);
	return 0;
}

static void xwl_close(struct sweets_view *view) {
	wlr_xwayland_surface_close(xwl_from_view(view)->xsurface);
}

const struct sweets_view_impl sweets_xwayland_view_impl = {
	.get_geometry = xwl_get_geometry,
	.get_app_id = xwl_get_app_id,
	.get_title = xwl_get_title,
	.set_activated = xwl_set_activated,
	.set_fullscreen = xwl_set_fullscreen,
	.set_tiled = xwl_set_tiled,
	.configure = xwl_configure,
	.close = xwl_close,
	.focus_intent = xwl_focus_intent,
};
