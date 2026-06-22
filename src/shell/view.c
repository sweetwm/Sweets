#include <wlr/util/box.h>

#include "shell/view.h"

struct wlr_box sweets_view_geometry(struct sweets_view *view) {
	struct wlr_box geo = {0};
	view->impl->get_geometry(view, &geo);
	return geo;
}

const char *sweets_view_app_id(struct sweets_view *view) {
	return view->impl->get_app_id(view);
}

const char *sweets_view_title(struct sweets_view *view) {
	return view->impl->get_title(view);
}

void sweets_view_set_activated(struct sweets_view *view, bool activated) {
	view->impl->set_activated(view, activated);
}

void sweets_view_notify_fullscreen(struct sweets_view *view, bool fullscreen) {
	view->impl->set_fullscreen(view, fullscreen);
}

void sweets_view_set_tiled(struct sweets_view *view, uint32_t edges) {
	view->impl->set_tiled(view, edges);
}

uint32_t sweets_view_configure(
	struct sweets_view *view, int width, int height) {
	return view->impl->configure(view, width, height);
}

void sweets_view_send_close(struct sweets_view *view) {
	view->impl->close(view);
}
