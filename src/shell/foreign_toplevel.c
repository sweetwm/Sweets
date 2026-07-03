#include "shell/foreign_toplevel.h"

#include <wlr/types/wlr_ext_foreign_toplevel_list_v1.h>
#include <wlr/types/wlr_foreign_toplevel_management_v1.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "ipc/event.h"
#include "output/output.h"
#include "scene/tabbar.h"
#include "shell/view/display_mode.h"
#include "shell/view/minimize.h"
#include "shell/view/view.h"

static void foreign_handle_request_activate(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_request_activate);
	sweets_trace_focus("foreign_toplevel request_activate app=%s",
		view->xdg_toplevel->app_id != NULL ? view->xdg_toplevel->app_id
						   : "(none)");
	sweets_view_request_activate(view);
}

static void foreign_handle_request_maximize(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_request_maximize);
	struct wlr_foreign_toplevel_handle_v1_maximized_event *event = data;
	if (event->maximized) {
		sweets_view_set_mode(view, SWEETS_VIEW_MAXIMIZED);
	} else if (view->mode == SWEETS_VIEW_MAXIMIZED) {
		sweets_view_set_mode(view, SWEETS_VIEW_NORMAL);
	}
}

static void foreign_handle_request_minimize(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_request_minimize);
	struct wlr_foreign_toplevel_handle_v1_minimized_event *event = data;
	sweets_view_set_minimized(view, event->minimized);
}

static void foreign_handle_request_fullscreen(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_request_fullscreen);
	struct wlr_foreign_toplevel_handle_v1_fullscreen_event *event = data;
	sweets_view_set_fullscreen(view, event->fullscreen);
}

static void foreign_handle_request_close(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_request_close);
	sweets_view_close(view);
}

static void foreign_sync_title(struct sweets_view *view) {
	if (view->foreign_toplevel != NULL) {
		wlr_foreign_toplevel_handle_v1_set_title(view->foreign_toplevel,
			view->xdg_toplevel->title != NULL
				? view->xdg_toplevel->title
				: "");
	}
}

static void foreign_ext_sync(struct sweets_view *view) {
	if (view->ext_foreign_toplevel == NULL) {
		return;
	}
	struct wlr_ext_foreign_toplevel_handle_v1_state state = {
		.title = view->xdg_toplevel->title != NULL
				 ? view->xdg_toplevel->title
				 : "",
		.app_id = view->xdg_toplevel->app_id != NULL
				  ? view->xdg_toplevel->app_id
				  : "",
	};
	wlr_ext_foreign_toplevel_handle_v1_update_state(
		view->ext_foreign_toplevel, &state);
}

static void foreign_handle_set_title(struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_set_title);
	foreign_sync_title(view);
	foreign_ext_sync(view);
	// Refresh the tab strip so the renamed window's tab tracks its title
	sweets_tabbar_update(view->workspace);
	sweets_ipc_emit(view->compositor, SWEETS_IPC_EVENT_TITLE);
}

static void foreign_sync_app_id(struct sweets_view *view) {
	if (view->foreign_toplevel != NULL) {
		wlr_foreign_toplevel_handle_v1_set_app_id(
			view->foreign_toplevel,
			view->xdg_toplevel->app_id != NULL
				? view->xdg_toplevel->app_id
				: "");
	}
}

static void foreign_handle_set_app_id(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_set_app_id);
	foreign_sync_app_id(view);
	foreign_ext_sync(view);
}

static void foreign_ext_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, ext_foreign_destroy);
	wl_list_remove(&view->ext_foreign_destroy.link);
	view->ext_foreign_toplevel = NULL;
}

static void foreign_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, foreign_destroy);

	wl_list_remove(&view->foreign_request_activate.link);
	wl_list_remove(&view->foreign_request_maximize.link);
	wl_list_remove(&view->foreign_request_minimize.link);
	wl_list_remove(&view->foreign_request_fullscreen.link);
	wl_list_remove(&view->foreign_request_close.link);
	wl_list_remove(&view->foreign_destroy.link);
	wl_list_remove(&view->foreign_set_title.link);
	wl_list_remove(&view->foreign_set_app_id.link);
	view->foreign_toplevel = NULL;
}

bool sweets_foreign_toplevel_init(struct sweets_compositor *compositor) {
	compositor->foreign_toplevel_manager =
		wlr_foreign_toplevel_manager_v1_create(compositor->wl_display);
	if (compositor->foreign_toplevel_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create foreign toplevel manager");
		return false;
	}
	compositor->ext_foreign_toplevel_list =
		wlr_ext_foreign_toplevel_list_v1_create(
			compositor->wl_display, 1);
	if (compositor->ext_foreign_toplevel_list == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create ext-foreign-toplevel-list manager");
		return false;
	}
	return true;
}

void sweets_foreign_toplevel_finish(struct sweets_compositor *compositor) {
	compositor->foreign_toplevel_manager = NULL;
	compositor->ext_foreign_toplevel_list = NULL;
}

bool sweets_foreign_toplevel_create(struct sweets_view *view) {
	if (view->compositor->foreign_toplevel_manager == NULL) {
		return true;
	}
	view->foreign_toplevel = wlr_foreign_toplevel_handle_v1_create(
		view->compositor->foreign_toplevel_manager);
	if (view->foreign_toplevel == NULL) {
		wlr_log(WLR_ERROR, "failed to create foreign toplevel");
		return false;
	}
	view->foreign_toplevel->data = view;

	view->foreign_request_activate.notify = foreign_handle_request_activate;
	wl_signal_add(&view->foreign_toplevel->events.request_activate,
		&view->foreign_request_activate);
	view->foreign_request_maximize.notify = foreign_handle_request_maximize;
	wl_signal_add(&view->foreign_toplevel->events.request_maximize,
		&view->foreign_request_maximize);
	view->foreign_request_minimize.notify = foreign_handle_request_minimize;
	wl_signal_add(&view->foreign_toplevel->events.request_minimize,
		&view->foreign_request_minimize);
	view->foreign_request_fullscreen.notify =
		foreign_handle_request_fullscreen;
	wl_signal_add(&view->foreign_toplevel->events.request_fullscreen,
		&view->foreign_request_fullscreen);
	view->foreign_request_close.notify = foreign_handle_request_close;
	wl_signal_add(&view->foreign_toplevel->events.request_close,
		&view->foreign_request_close);
	view->foreign_destroy.notify = foreign_handle_destroy;
	wl_signal_add(&view->foreign_toplevel->events.destroy,
		&view->foreign_destroy);

	view->foreign_set_title.notify = foreign_handle_set_title;
	wl_signal_add(&view->xdg_toplevel->events.set_title,
		&view->foreign_set_title);
	view->foreign_set_app_id.notify = foreign_handle_set_app_id;
	wl_signal_add(&view->xdg_toplevel->events.set_app_id,
		&view->foreign_set_app_id);

	foreign_sync_title(view);
	foreign_sync_app_id(view);
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	if (view->compositor->ext_foreign_toplevel_list != NULL) {
		struct wlr_ext_foreign_toplevel_handle_v1_state state = {
			.title = view->xdg_toplevel->title != NULL
					 ? view->xdg_toplevel->title
					 : "",
			.app_id = view->xdg_toplevel->app_id != NULL
					  ? view->xdg_toplevel->app_id
					  : "",
		};
		view->ext_foreign_toplevel =
			wlr_ext_foreign_toplevel_handle_v1_create(
				view->compositor->ext_foreign_toplevel_list,
				&state);
		if (view->ext_foreign_toplevel != NULL) {
			view->ext_foreign_toplevel->data = view;
			view->ext_foreign_destroy.notify =
				foreign_ext_handle_destroy;
			wl_signal_add(
				&view->ext_foreign_toplevel->events.destroy,
				&view->ext_foreign_destroy);
		}
	}
	return true;
}

void sweets_foreign_toplevel_destroy(struct sweets_view *view) {
	if (view->foreign_toplevel != NULL) {
		wlr_foreign_toplevel_handle_v1_destroy(view->foreign_toplevel);
	}
	if (view->ext_foreign_toplevel != NULL) {
		wlr_ext_foreign_toplevel_handle_v1_destroy(
			view->ext_foreign_toplevel);
	}
}

void sweets_foreign_toplevel_update_outputs(struct sweets_view *view) {
	if (view->foreign_toplevel == NULL) {
		return;
	}
	struct wlr_output *active =
		view->workspace != NULL && view->workspace->output != NULL
			? view->workspace->output->wlr_output
			: NULL;
	struct sweets_output *output;
	wl_list_for_each (output, &view->compositor->outputs, link) {
		if (output->wlr_output == active) {
			wlr_foreign_toplevel_handle_v1_output_enter(
				view->foreign_toplevel, output->wlr_output);
		} else {
			wlr_foreign_toplevel_handle_v1_output_leave(
				view->foreign_toplevel, output->wlr_output);
		}
	}
}

void sweets_foreign_toplevel_update_state(struct sweets_view *view) {
	if (view->foreign_toplevel == NULL) {
		return;
	}
	bool focused = sweets_view_focused(view->compositor) == view;
	wlr_foreign_toplevel_handle_v1_set_activated(
		view->foreign_toplevel, focused);
	wlr_foreign_toplevel_handle_v1_set_fullscreen(
		view->foreign_toplevel, view->mode == SWEETS_VIEW_FULLSCREEN);
	wlr_foreign_toplevel_handle_v1_set_maximized(
		view->foreign_toplevel, view->mode == SWEETS_VIEW_MAXIMIZED);
	wlr_foreign_toplevel_handle_v1_set_minimized(
		view->foreign_toplevel, view->minimized);
}
