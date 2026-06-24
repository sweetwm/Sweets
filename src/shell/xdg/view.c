#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/close.h"
#include "shell/view/display_mode.h"
#include "shell/view/resize_transaction.h"
#include "shell/view/transaction.h"
#include "shell/view/view.h"
#include "shell/xdg/popup.h"
#include "shell/xdg/view.h"
#include "workspace/scratchpad.h"
#include "workspace/workspace.h"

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
	// Skip redundant configures
	if (view->xdg_toplevel->scheduled.tiled != edges) {
		wlr_xdg_toplevel_set_tiled(view->xdg_toplevel, edges);
	}
}

static uint32_t xdg_configure(struct sweets_view *view, struct wlr_box box) {
	// xdg positions via the scene graph, so only the size is sent
	return wlr_xdg_toplevel_set_size(
		view->xdg_toplevel, box.width, box.height);
}

static void xdg_close(struct sweets_view *view) {
	wlr_xdg_toplevel_send_close(view->xdg_toplevel);
}

static const struct sweets_view_impl sweets_xdg_view_impl = {
	.get_geometry = xdg_get_geometry,
	.get_app_id = xdg_get_app_id,
	.get_title = xdg_get_title,
	.set_activated = xdg_set_activated,
	.set_fullscreen = xdg_set_fullscreen,
	.set_tiled = xdg_set_tiled,
	.configure = xdg_configure,
	.close = xdg_close,
};

static int frame_callback_count(struct wlr_surface *surface) {
	int count = 0;
	struct wl_list *list = &surface->current.frame_callback_list;
	for (struct wl_list *link = list->next; link != list;
		link = link->next) {
		count++;
	}
	return count;
}

static void trace_view(struct sweets_view *view, const char *event) {
	if (!sweets_trace_reveal_enabled()) {
		return;
	}
	struct wlr_xdg_surface *xdg_surface = view->xdg_toplevel->base;
	struct wlr_surface *surface = xdg_surface->surface;
	struct wlr_box geo = xdg_surface->geometry;
	const char *app_id = view->xdg_toplevel->app_id;
	sweets_trace_reveal(
		"view=%p +%.1fms %s app=%s commits=%u initial=%d mapped=%d "
		"revealed=%d pending=%d geo=%dx%d pending_slot=%dx%d "
		"frame_callbacks=%d",
		(void *)view, sweets_timer_elapsed_ms(&view->created_at), event,
		app_id ? app_id : "(none)", view->commit_count,
		xdg_surface->initial_commit, surface->mapped, view->revealed,
		view->pending_dirty, geo.width, geo.height, view->pending_w,
		view->pending_h, frame_callback_count(surface));
}

static void view_handle_map(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, map);
	trace_view(view, "map");
	sweets_view_map_common(view);
}

static void view_handle_unmap(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, unmap);
	trace_view(view, "unmap");
	sweets_view_unmap_common(view);
}

static void view_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, commit);
	view->commit_count++;
	trace_view(view, "commit");

	if (view->xdg_toplevel->base->initial_commit) {
		if (view->compositor->resize_workspace != NULL) {
			sweets_resize_transaction_cancel(view->compositor);
		}
		// Resolve window rules and place the view before its first
		// buffer
		sweets_view_place_mapped(view);
		// Honor a client that mapped straight into fullscreen
		if (view->xdg_toplevel->requested.fullscreen) {
			sweets_view_set_fullscreen(view, true);
		}
		return;
	}
	if (sweets_resize_transaction_handle_commit(view)) {
		return;
	}

	if (view->floating && view->mode == SWEETS_VIEW_NORMAL) {
		// During an interactive resize the grab drives the border from
		// the requested size; honoring a client's quantized commit here
		// (foot's cell grid) would make the border jitter
		struct sweets_seat *seat = view->compositor->seat;
		bool interactive_resize =
			seat->grab.mode == SWEETS_GRAB_RESIZE &&
			seat->grab.view == view;
		if (!interactive_resize) {
			// Floating keeps its natural size: wrap the border
			// around the committed buffer
			struct wlr_box geo = view->xdg_toplevel->base->geometry;
			sweets_border_set_content(view, geo.width, geo.height);
		}
		// Drop any transient clip left by leaving maximize once the
		// resized buffer has arrived
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);
		// A window floated on map (window rule) has no real size until
		// its first buffer; center and reveal it once that size arrives
		if (!view->revealed && view->workspace != NULL) {
			sweets_layout_center_floating(
				view, view->workspace->output);
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, true);
			view->revealed = true;
			sweets_border_set_focused(view,
				sweets_view_focused(view->compositor) == view);
		}
		return;
	}

	struct wlr_box geo = view->xdg_toplevel->base->geometry;
	if (view->pending_dirty && geo.width >= view->pending_w &&
		geo.height >= view->pending_h) {
		trace_view(view,
			view->revealed ? "apply-pending" : "first-reveal");
		if (!view->revealed &&
			sweets_transaction_defer_first_reveal(view)) {
			return;
		}
		sweets_transaction_apply_pending(view);
		sweets_close_snapshots_maybe_finish(
			view->compositor, view->workspace);
	} else if (view->tile_w > 0 && view->tile_h > 0) {
		// Keep the border pinned to the (current) slot
		sweets_border_set_content(view, view->tile_w, view->tile_h);
	}
}

static void view_handle_new_popup(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, new_popup);
	struct wlr_xdg_popup *xdg_popup = data;
	struct sweets_output *scratchpad_output =
		sweets_scratchpad_output(view->compositor);
	struct wlr_output *output =
		view->scratchpad
			? (scratchpad_output != NULL
					  ? scratchpad_output->wlr_output
					  : NULL)
			: (view->workspace != NULL
					  ? view->workspace->output->wlr_output
					  : NULL);
	sweets_popup_create(
		view->compositor, xdg_popup, view->surface_tree, output);
}

static void view_handle_request_move(struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_move);
	sweets_grab_begin_move(view->compositor->seat, view);
}

static void view_handle_request_resize(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_resize);
	struct wlr_xdg_toplevel_resize_event *event = data;
	sweets_grab_begin_resize(view->compositor->seat, view, event->edges);
}

static void view_handle_request_fullscreen(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_fullscreen);
	sweets_view_set_fullscreen(
		view, view->xdg_toplevel->requested.fullscreen);
}

static void view_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, destroy);
	trace_view(view, "destroy");
	if (view->workspace == view->compositor->resize_workspace) {
		sweets_resize_transaction_cancel(view->compositor);
	}
	sweets_grab_cancel_view(view->compositor->seat, view);

	bool was_scratchpad = view->scratchpad;
	wl_list_remove(&view->link);
	if (was_scratchpad) {
		sweets_scratchpad_view_unmapped(view->compositor);
	}
	wl_list_remove(&view->map.link);
	wl_list_remove(&view->unmap.link);
	wl_list_remove(&view->commit.link);
	wl_list_remove(&view->destroy.link);
	wl_list_remove(&view->new_popup.link);
	wl_list_remove(&view->request_move.link);
	wl_list_remove(&view->request_resize.link);
	wl_list_remove(&view->request_fullscreen.link);
	sweets_foreign_toplevel_destroy(view);
	sweets_transaction_destroy(view);

	if (view->close_snapshot != NULL) {
		wlr_scene_node_destroy(&view->close_snapshot->node);
		view->close_snapshot = NULL;
	}
	if (view->close_snapshot_timer != NULL) {
		wl_event_source_remove(view->close_snapshot_timer);
		view->close_snapshot_timer = NULL;
	}
	wlr_scene_node_destroy(&view->scene_tree->node);
	free(view);
}

void sweets_xdg_view_create(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel) {
	struct sweets_view *view = calloc(1, sizeof(*view));
	if (view == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate view");
		return;
	}
	view->compositor = compositor;
	view->impl = &sweets_xdg_view_impl;
	view->type = SWEETS_VIEW_XDG;
	view->xdg_toplevel = xdg_toplevel;
	view->surface = xdg_toplevel->base->surface;
	view->stack_weight = 1.0;
	wl_list_init(&view->link);
	sweets_timer_start(&view->created_at);
	trace_view(view, "create");

	view->scene_tree = wlr_scene_tree_create(compositor->normal_tree);
	view->scene_tree->node.data = view;

	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	view->surface_tree = wlr_scene_xdg_surface_create(
		view->scene_tree, xdg_toplevel->base);
	xdg_toplevel->base->data = view->surface_tree;
	sweets_border_create(view);
	if (!sweets_foreign_toplevel_create(view)) {
		wlr_scene_node_destroy(&view->scene_tree->node);
		free(view);
		return;
	}

	view->map.notify = view_handle_map;
	wl_signal_add(&xdg_toplevel->base->surface->events.map, &view->map);
	view->unmap.notify = view_handle_unmap;
	wl_signal_add(&xdg_toplevel->base->surface->events.unmap, &view->unmap);
	view->commit.notify = view_handle_commit;
	wl_signal_add(
		&xdg_toplevel->base->surface->events.commit, &view->commit);
	view->destroy.notify = view_handle_destroy;
	wl_signal_add(&xdg_toplevel->events.destroy, &view->destroy);
	view->new_popup.notify = view_handle_new_popup;
	wl_signal_add(&xdg_toplevel->base->events.new_popup, &view->new_popup);
	view->request_move.notify = view_handle_request_move;
	wl_signal_add(&xdg_toplevel->events.request_move, &view->request_move);
	view->request_resize.notify = view_handle_request_resize;
	wl_signal_add(
		&xdg_toplevel->events.request_resize, &view->request_resize);
	view->request_fullscreen.notify = view_handle_request_fullscreen;
	wl_signal_add(&xdg_toplevel->events.request_fullscreen,
		&view->request_fullscreen);
}
