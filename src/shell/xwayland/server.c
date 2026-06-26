#include <stdlib.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/util/log.h>
#include <wlr/xcursor.h>
#include <wlr/xwayland.h>
#include <wlr/xwayland/shell.h>
#include <xcb/xcb.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "shell/xwayland/server.h"
#include "shell/xwayland/unmanaged.h"
#include "shell/xwayland/view.h"

struct sweets_xwayland {
	struct sweets_compositor *compositor;
	struct wlr_xwayland *wlr_xwayland;
	struct wl_listener ready;
	struct wl_listener new_surface;
};

static void handle_ready(struct wl_listener *listener, void *data) {
	struct sweets_xwayland *xwayland =
		wl_container_of(listener, xwayland, ready);
	struct sweets_seat *seat = xwayland->compositor->seat;

	wlr_xwayland_set_seat(xwayland->wlr_xwayland, seat->wlr_seat);

	// Match the rest of the compositor's cursor for X11 clients
	struct wlr_xcursor *xcursor = wlr_xcursor_manager_get_xcursor(
		seat->xcursor_manager, "default", 1);
	if (xcursor != NULL) {
		struct wlr_xcursor_image *image = xcursor->images[0];
		struct wlr_buffer *buffer = wlr_xcursor_image_get_buffer(image);
		if (buffer != NULL) {
			wlr_xwayland_set_cursor(xwayland->wlr_xwayland, buffer,
				(int32_t)image->hotspot_x,
				(int32_t)image->hotspot_y);
		}
	}
	wlr_log(WLR_INFO, "XWayland ready");
}

static void handle_new_surface(struct wl_listener *listener, void *data) {
	struct sweets_xwayland *xwayland =
		wl_container_of(listener, xwayland, new_surface);
	struct wlr_xwayland_surface *xsurface = data;

	if (xsurface->override_redirect) {
		sweets_xwayland_unmanaged_create(
			xwayland->compositor, xsurface, false);
		return;
	}
	sweets_xwayland_view_create(xwayland->compositor, xsurface, false);
}

bool sweets_xwayland_init(struct sweets_compositor *compositor) {
	struct sweets_xwayland *xwayland = calloc(1, sizeof(*xwayland));
	if (xwayland == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate XWayland state");
		return false;
	}
	xwayland->compositor = compositor;

	// lazy=true: the Xwayland process spawns on the first X11 client
	xwayland->wlr_xwayland = wlr_xwayland_create(
		compositor->wl_display, compositor->wlr_compositor, true);
	if (xwayland->wlr_xwayland == NULL) {
		wlr_log(WLR_ERROR, "failed to create XWayland server");
		free(xwayland);
		return false;
	}

	xwayland->ready.notify = handle_ready;
	wl_signal_add(&xwayland->wlr_xwayland->events.ready, &xwayland->ready);
	xwayland->new_surface.notify = handle_new_surface;
	wl_signal_add(&xwayland->wlr_xwayland->events.new_surface,
		&xwayland->new_surface);

	setenv("DISPLAY", xwayland->wlr_xwayland->display_name, true);
	compositor->xwayland = xwayland;
	wlr_log(WLR_INFO, "XWayland on DISPLAY=%s (lazy)",
		xwayland->wlr_xwayland->display_name);
	return true;
}

void sweets_xwayland_finish(struct sweets_compositor *compositor) {
	struct sweets_xwayland *xwayland = compositor->xwayland;
	if (xwayland == NULL) {
		return;
	}
	wl_list_remove(&xwayland->ready.link);
	wl_list_remove(&xwayland->new_surface.link);
	wlr_xwayland_destroy(xwayland->wlr_xwayland);
	free(xwayland);
	compositor->xwayland = NULL;
	unsetenv("DISPLAY");
}

void sweets_xwayland_flush(struct sweets_compositor *compositor) {
	struct sweets_xwayland *xwayland = compositor->xwayland;
	if (xwayland == NULL) {
		return;
	}
	xcb_connection_t *xcb =
		wlr_xwayland_get_xwm_connection(xwayland->wlr_xwayland);
	if (xcb != NULL) {
		xcb_flush(xcb);
	}
}

struct wl_global *sweets_xwayland_shell_global(
	const struct sweets_compositor *compositor) {
	if (compositor->xwayland == NULL ||
		compositor->xwayland->wlr_xwayland->shell_v1 == NULL) {
		return NULL;
	}
	return compositor->xwayland->wlr_xwayland->shell_v1->global;
}

bool sweets_xwayland_is_server_client(
	const struct sweets_compositor *compositor,
	const struct wl_client *client) {
	// Server is NULL until Xwayland lazily starts; no client matches then
	if (compositor->xwayland == NULL ||
		compositor->xwayland->wlr_xwayland->server == NULL) {
		return false;
	}
	return client == compositor->xwayland->wlr_xwayland->server->client;
}
