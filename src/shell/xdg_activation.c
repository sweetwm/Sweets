#include "shell/xdg_activation.h"

#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_xdg_activation_v1.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor.h"
#include "diagnostics/trace.h"
#include "session/lock.h"
#include "shell/view.h"

static void activation_handle_request(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, xdg_activation_request);
	struct wlr_xdg_activation_v1_request_activate_event *event = data;
	if (sweets_session_lock_active(compositor)) {
		return;
	}

	struct sweets_view *view =
		sweets_view_from_surface(compositor, event->surface);
	if (view == NULL || !view->xdg_toplevel->base->surface->mapped) {
		return;
	}
	sweets_trace_focus("xdg_activation request app=%s",
		view->xdg_toplevel->app_id != NULL ? view->xdg_toplevel->app_id
						   : "(none)");
	sweets_view_request_activate(view);
}

static void activation_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, xdg_activation_destroy);

	wl_list_remove(&compositor->xdg_activation_request.link);
	wl_list_remove(&compositor->xdg_activation_destroy.link);
	compositor->xdg_activation = NULL;
}

bool sweets_xdg_activation_init(struct sweets_compositor *compositor) {
	compositor->xdg_activation =
		wlr_xdg_activation_v1_create(compositor->wl_display);
	if (compositor->xdg_activation == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-activation manager");
		return false;
	}

	compositor->xdg_activation_request.notify = activation_handle_request;
	wl_signal_add(&compositor->xdg_activation->events.request_activate,
		&compositor->xdg_activation_request);
	compositor->xdg_activation_destroy.notify = activation_handle_destroy;
	wl_signal_add(&compositor->xdg_activation->events.destroy,
		&compositor->xdg_activation_destroy);
	return true;
}

void sweets_xdg_activation_finish(struct sweets_compositor *compositor) {
	if (compositor->xdg_activation == NULL) {
		return;
	}
	wl_list_remove(&compositor->xdg_activation_request.link);
	wl_list_remove(&compositor->xdg_activation_destroy.link);
	compositor->xdg_activation = NULL;
}
