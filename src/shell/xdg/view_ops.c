#include "shell/xdg/view_ops.h"

#include <wlr/types/wlr_xdg_shell.h>

#include "shell/view/view.h"

static void xdg_get_geometry(struct sweets_view *view, struct wlr_box *geo) {
	*geo = view->xdg_toplevel->base->geometry;
}

static const char *xdg_get_app_id(struct sweets_view *view) {
	return view->xdg_toplevel->app_id;
}

static const char *xdg_get_title(struct sweets_view *view) {
	return view->xdg_toplevel->title;
}

static void xdg_set_activated(struct sweets_view *view, bool activated) {
	wlr_xdg_toplevel_set_activated(view->xdg_toplevel, activated);
}

static void xdg_set_fullscreen(struct sweets_view *view, bool fullscreen) {
	wlr_xdg_toplevel_set_fullscreen(view->xdg_toplevel, fullscreen);
}

static void xdg_set_tiled(struct sweets_view *view, uint32_t edges) {
	if (view->xdg_toplevel->scheduled.tiled != edges) {
		wlr_xdg_toplevel_set_tiled(view->xdg_toplevel, edges);
	}
}

static uint32_t xdg_configure(struct sweets_view *view, struct wlr_box box) {
	return wlr_xdg_toplevel_set_size(
		view->xdg_toplevel, box.width, box.height);
}

static void xdg_close(struct sweets_view *view) {
	wlr_xdg_toplevel_send_close(view->xdg_toplevel);
}

const struct sweets_view_impl sweets_xdg_view_impl = {
	.get_geometry = xdg_get_geometry,
	.get_app_id = xdg_get_app_id,
	.get_title = xdg_get_title,
	.set_activated = xdg_set_activated,
	.set_fullscreen = xdg_set_fullscreen,
	.set_tiled = xdg_set_tiled,
	.configure = xdg_configure,
	.close = xdg_close,
};
