#include "shell/xdg/toplevel_icon.h"

#include <stdlib.h>
#include <string.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/types/wlr_xdg_toplevel_icon_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "shell/view/view.h"
#include "shell/xdg/view.h"

static int icon_sizes[] = {16, 24, 32, 48, 64};

static void handle_set_icon(struct wl_listener *listener, void *data) {
	(void)listener;
	struct wlr_xdg_toplevel_icon_manager_v1_set_icon_event *event = data;

	struct sweets_view *view =
		sweets_xdg_view_from_toplevel(event->toplevel);
	if (view == NULL) {
		return;
	}

	free(view->icon_name);
	view->icon_name = NULL;
	if (event->icon != NULL && event->icon->name != NULL) {
		view->icon_name = strdup(event->icon->name);
	}
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor = wl_container_of(
		listener, compositor, xdg_toplevel_icon_destroy);
	wl_list_remove(&compositor->xdg_toplevel_icon_set.link);
	wl_list_remove(&compositor->xdg_toplevel_icon_destroy.link);
	compositor->xdg_toplevel_icon_manager = NULL;
}

bool sweets_xdg_toplevel_icon_init(struct sweets_compositor *compositor) {
	compositor->xdg_toplevel_icon_manager =
		wlr_xdg_toplevel_icon_manager_v1_create(
			compositor->wl_display, 1);
	if (compositor->xdg_toplevel_icon_manager == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create xdg-toplevel-icon manager");
		return false;
	}
	wlr_xdg_toplevel_icon_manager_v1_set_sizes(
		compositor->xdg_toplevel_icon_manager, icon_sizes,
		sizeof(icon_sizes) / sizeof(icon_sizes[0]));

	compositor->xdg_toplevel_icon_set.notify = handle_set_icon;
	wl_signal_add(&compositor->xdg_toplevel_icon_manager->events.set_icon,
		&compositor->xdg_toplevel_icon_set);
	compositor->xdg_toplevel_icon_destroy.notify = handle_destroy;
	wl_signal_add(&compositor->xdg_toplevel_icon_manager->events.destroy,
		&compositor->xdg_toplevel_icon_destroy);
	return true;
}

void sweets_xdg_toplevel_icon_finish(struct sweets_compositor *compositor) {
	if (compositor->xdg_toplevel_icon_manager == NULL) {
		return;
	}
	wl_list_remove(&compositor->xdg_toplevel_icon_set.link);
	wl_list_remove(&compositor->xdg_toplevel_icon_destroy.link);
	compositor->xdg_toplevel_icon_manager = NULL;
}
