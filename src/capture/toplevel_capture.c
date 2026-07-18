#include "capture/capture.h"

#include <wlr/types/wlr_ext_foreign_toplevel_list_v1.h>
#include <wlr/types/wlr_ext_image_capture_source_v1.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "scene/border.h"
#include "shell/view/view.h"

#define SWEETS_FOREIGN_TOPLEVEL_IMAGE_CAPTURE_VERSION 1

static void capture_source_handle_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, capture_source_destroy);
	wl_list_remove(&view->capture_source_destroy.link);
	view->capture_source = NULL;
}

static struct wlr_ext_image_capture_source_v1 *view_capture_source(
	struct sweets_view *view) {
	if (view->capture_source != NULL) {
		return view->capture_source;
	}
	// Only XDG toplevels publish an ext-foreign-toplevel handle to capture
	if (view->type != SWEETS_VIEW_XDG || view->xdg_toplevel == NULL) {
		return NULL;
	}
	if (view->capture_scene == NULL) {
		view->capture_scene = wlr_scene_create();
		if (view->capture_scene == NULL) {
			return NULL;
		}
		view->capture_scene->restack_xwayland_surfaces = false;
		if (wlr_scene_xdg_surface_create(&view->capture_scene->tree,
			    view->xdg_toplevel->base) == NULL) {
			wlr_scene_node_destroy(&view->capture_scene->tree.node);
			view->capture_scene = NULL;
			return NULL;
		}
		sweets_border_refresh_capture(view);
	}
	view->capture_source =
		wlr_ext_image_capture_source_v1_create_with_scene_node(
			&view->capture_scene->tree.node,
			view->compositor->event_loop,
			view->compositor->allocator,
			view->compositor->renderer);
	if (view->capture_source == NULL) {
		return NULL;
	}
	view->capture_source_destroy.notify = capture_source_handle_destroy;
	wl_signal_add(&view->capture_source->events.destroy,
		&view->capture_source_destroy);
	return view->capture_source;
}

static void handle_capture_request(struct wl_listener *listener, void *data) {
	struct wlr_ext_foreign_toplevel_image_capture_source_manager_v1_request
		*request = data;
	struct sweets_view *view = request->toplevel_handle->data;
	if (view == NULL) {
		return;
	}
	struct wlr_ext_image_capture_source_v1 *source =
		view_capture_source(view);
	if (source == NULL) {
		return;
	}
	wlr_ext_foreign_toplevel_image_capture_source_manager_v1_request_accept(
		request, source);
}

static void handle_manager_destroy(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor = wl_container_of(
		listener, compositor, foreign_toplevel_capture_manager_destroy);
	wl_list_remove(&compositor->foreign_toplevel_capture_request.link);
	wl_list_remove(
		&compositor->foreign_toplevel_capture_manager_destroy.link);
	compositor->foreign_toplevel_capture_manager = NULL;
}

bool sweets_toplevel_capture_init(struct sweets_compositor *compositor) {
	compositor->foreign_toplevel_capture_manager =
		wlr_ext_foreign_toplevel_image_capture_source_manager_v1_create(
			compositor->wl_display,
			SWEETS_FOREIGN_TOPLEVEL_IMAGE_CAPTURE_VERSION);
	if (compositor->foreign_toplevel_capture_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create foreign-toplevel image "
				   "capture manager");
		return false;
	}
	compositor->foreign_toplevel_capture_request.notify =
		handle_capture_request;
	wl_signal_add(&compositor->foreign_toplevel_capture_manager->events
			      .new_request,
		&compositor->foreign_toplevel_capture_request);
	compositor->foreign_toplevel_capture_manager_destroy.notify =
		handle_manager_destroy;
	wl_signal_add(
		&compositor->foreign_toplevel_capture_manager->events.destroy,
		&compositor->foreign_toplevel_capture_manager_destroy);
	return true;
}

void sweets_view_capture_finish(struct sweets_view *view) {
	if (view->capture_source != NULL) {
		wl_list_remove(&view->capture_source_destroy.link);
		view->capture_source = NULL;
	}
	if (view->capture_scene != NULL) {
		wlr_scene_node_destroy(&view->capture_scene->tree.node);
		view->capture_scene = NULL;
	}
}
