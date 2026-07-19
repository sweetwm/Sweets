#include <stdlib.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "anim/view/move.h"
#include "anim/view/open.h"
#include "anim/workspace/slide.h"
#include "capture/capture.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "layout/placement/floating.h"
#include "output/output.h"
#include "scene/border.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/navigation/restore.h"
#include "shell/view/close.h"
#include "shell/view/display_mode.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/surface_clip.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "shell/xdg/construction.h"
#include "shell/xdg/decoration.h"
#include "shell/xdg/interactive.h"
#include "shell/xdg/popup.h"
#include "shell/xdg/view.h"
#include "shell/xdg/view_ops.h"
#include "workspace/workspace.h"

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
		"revealed=%d pending=%d serial=%u/%u geo=%d,%d %dx%d "
		"surface=%dx%d pending_slot=%dx%d frame_callbacks=%d",
		(void *)view, sweets_timer_elapsed_ms(&view->created_at), event,
		app_id ? app_id : "(none)", view->commit_count,
		xdg_surface->initial_commit, surface->mapped, view->revealed,
		view->pending_dirty, xdg_surface->current.configure_serial,
		view->txn.serial, geo.x, geo.y, geo.width, geo.height,
		surface->current.width, surface->current.height,
		view->pending_w, view->pending_h,
		frame_callback_count(surface));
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
		// A new window ends any in-progress interactive resize
		sweets_resize_grab_abort(view->compositor);
		// Fold server-side decoration into the first tiled configure
		sweets_decoration_apply_for_toplevel(
			view->compositor, view->xdg_toplevel);
		// Resolve window rules and place the view before its first
		// buffer
		sweets_view_place_mapped(view);
		// Honor a client that mapped straight into fullscreen
		if (view->xdg_toplevel->requested.fullscreen) {
			sweets_view_set_fullscreen(view, true);
		}
		return;
	}
	sweets_border_refresh_capture(view);

	// A minimized window stays hidden regardless of client commits
	if (view->minimized) {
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
			sweets_view_sync_focus_borders(view->workspace);
			sweets_anim_open_begin(view);
		}
		// a mid-slide commit just reset the border/clip; re-clamp it
		sweets_ws_slide_reclip(view);
		return;
	}

	if (sweets_txn_notify_ready(view)) {
		return;
	}
	if (view->tile_w > 0 && view->tile_h > 0) {
		// Keep the border pinned to the current slot
		sweets_border_set_content(view, view->tile_w, view->tile_h);
		// Restore clip offsets after a settled fullscreen transition
		sweets_view_clip_surface(view, view->tile_w, view->tile_h);
	}
	// Commits reset logical geometry; restore any transient visual box
	sweets_anim_move_reapply(view);
	sweets_ws_slide_reclip(view);
}

static void view_handle_new_popup(struct wl_listener *listener, void *data) {
	struct sweets_view *view = wl_container_of(listener, view, new_popup);
	struct wlr_xdg_popup *xdg_popup = data;
	struct wlr_output *output =
		view->workspace != NULL && view->workspace->output != NULL
			? view->workspace->output->wlr_output
			: NULL;
	sweets_popup_create(
		view->compositor, xdg_popup, view->surface_tree, output);
}

static void view_handle_request_move(struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_move);
	struct wlr_xdg_toplevel_move_event *event = data;
	struct wlr_seat *seat = view->compositor->seat->wlr_seat;
	if (event->toplevel != view->xdg_toplevel ||
		!sweets_xdg_interactive_request_valid(
			seat, event->seat, view->surface, event->serial)) {
		wlr_log(WLR_DEBUG, "ignoring unauthorized XDG move request");
		return;
	}
	sweets_grab_begin_move(view->compositor->seat, view);
}

static void view_handle_request_resize(
	struct wl_listener *listener, void *data) {
	struct sweets_view *view =
		wl_container_of(listener, view, request_resize);
	struct wlr_xdg_toplevel_resize_event *event = data;
	struct wlr_seat *seat = view->compositor->seat->wlr_seat;
	if (event->toplevel != view->xdg_toplevel ||
		!sweets_xdg_resize_edges_valid(event->edges) ||
		!sweets_xdg_interactive_request_valid(
			seat, event->seat, view->surface, event->serial)) {
		wlr_log(WLR_DEBUG, "ignoring unauthorized XDG resize request");
		return;
	}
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
	sweets_anim_open_forget(view);
	sweets_grab_cancel_view(view->compositor->seat, view);
	sweets_view_slot_forget(view->compositor, view);

	if (view->workspace != NULL) {
		wl_list_remove(&view->link);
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
	sweets_view_capture_finish(view);
	sweets_txn_forget_view(view);

	sweets_view_remove_saved_buffer(view);
	if (view->close_snapshot != NULL) {
		wlr_scene_node_destroy(&view->close_snapshot->node);
		view->close_snapshot = NULL;
	}
	if (view->close_snapshot_timer != NULL) {
		wl_event_source_remove(view->close_snapshot_timer);
		view->close_snapshot_timer = NULL;
	}
	wlr_scene_node_destroy(&view->scene_tree->node);
	free(view->icon_name);
	free(view);
}

struct sweets_view *sweets_xdg_view_from_toplevel(
	struct wlr_xdg_toplevel *toplevel) {
	struct wlr_scene_tree *surface_tree = toplevel->base->data;
	if (surface_tree == NULL || surface_tree->node.parent == NULL) {
		return NULL;
	}
	return surface_tree->node.parent->node.data;
}

static void view_created(struct sweets_view *view) {
	trace_view(view, "create");
}

bool sweets_xdg_view_create(struct sweets_compositor *compositor,
	struct wlr_xdg_toplevel *xdg_toplevel) {
	const struct sweets_xdg_view_events events = {
		.created = view_created,
		.map = view_handle_map,
		.unmap = view_handle_unmap,
		.commit = view_handle_commit,
		.destroy = view_handle_destroy,
		.new_popup = view_handle_new_popup,
		.request_move = view_handle_request_move,
		.request_resize = view_handle_request_resize,
		.request_fullscreen = view_handle_request_fullscreen,
	};
	return sweets_xdg_view_construct(
		compositor, xdg_toplevel, &sweets_xdg_view_impl, &events);
}
