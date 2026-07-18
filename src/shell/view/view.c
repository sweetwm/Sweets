#include <time.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "anim/layout/cover.h"
#include "anim/view/mode_cover.h"
#include "anim/view/move.h"
#include "anim/view/open.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "input/seat/grab.h"
#include "ipc/event.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/placement/floating.h"
#include "output/output.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/rules.h"
#include "shell/view/close.h"
#include "shell/view/display_mode.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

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

uint32_t sweets_view_configure(struct sweets_view *view, struct wlr_box box) {
	return view->impl->configure(view, box);
}

struct frame_done_data {
	struct timespec when;
	bool sent;
};

static void send_frame_done_iterator(
	struct wlr_surface *surface, int sx, int sy, void *data) {
	struct frame_done_data *frame = data;
	if (wl_list_empty(&surface->current.frame_callback_list)) {
		return;
	}
	wlr_surface_send_frame_done(surface, &frame->when);
	frame->sent = true;
}

bool sweets_view_send_frame_done(struct sweets_view *view) {
	if (view->surface == NULL) {
		return false;
	}
	struct frame_done_data frame = {0};
	clock_gettime(CLOCK_MONOTONIC, &frame.when);
	wlr_surface_for_each_surface(
		view->surface, send_frame_done_iterator, &frame);
	return frame.sent;
}

void sweets_view_send_close(struct sweets_view *view) {
	view->impl->close(view);
}

enum sweets_focus_intent sweets_view_focus_intent(struct sweets_view *view) {
	if (view->impl->focus_intent != NULL) {
		return view->impl->focus_intent(view);
	}
	return SWEETS_FOCUS_ALWAYS;
}

bool sweets_view_accepts_auto_focus(struct sweets_view *view) {
	enum sweets_focus_intent intent = sweets_view_focus_intent(view);
	return intent == SWEETS_FOCUS_ALWAYS || intent == SWEETS_FOCUS_LIKELY;
}

void sweets_view_place_mapped(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_view_rule_result rule = sweets_view_rules_resolve(view);
	struct sweets_output *output =
		rule.output != NULL ? rule.output
				    : sweets_output_current(compositor);
	sweets_ws_slide_prepare_mutation(output);
	int workspace =
		rule.has_workspace
			? rule.workspace
			: (output != NULL ? output->active_workspace : 0);
	bool redirected = rule.output != NULL || rule.has_workspace;
	// Position must be set before any placement so floating paths honor it
	if (rule.has_anchor) {
		view->anchor = rule.anchor;
		view->has_coords = false;
	}
	if (rule.has_coords) {
		view->has_coords = true;
		view->coords_x = rule.coords_x;
		view->coords_y = rule.coords_y;
	}
	if (!redirected && sweets_special_workspace_visible(compositor)) {
		sweets_special_workspace_assign_view(view);
	} else {
		sweets_view_assign_workspace_on(
			compositor, view, output, workspace);
	}
	bool toggle_floating =
		rule.has_floating && rule.floating != view->floating;
	if (toggle_floating) {
		sweets_view_toggle_floating(view);
	} else {
		sweets_layout_arrange(compositor);
	}
	// Custom open size applies to floating windows only
	if (rule.has_size && view->floating && view->workspace != NULL) {
		sweets_layout_apply_floating_rule_size(
			view, rule.width, rule.height);
	}

	if (redirected && output != NULL && view->workspace != NULL) {
		bool hidden = view->workspace !=
			      &output->workspaces[output->active_workspace];
		if (hidden) {
			sweets_workspace_switch(compositor, output, workspace);
		} else if (output != compositor->active_output) {
			sweets_output_activate(compositor, output);
		}
	}

	bool auto_focus = !sweets_session_lock_active(compositor) &&
			  sweets_view_accepts_auto_focus(view);
	bool explicit_focus = rule.has_focus && rule.focus;
	if (rule.has_focus) {
		auto_focus = rule.focus && auto_focus;
	}
	struct sweets_view *special =
		sweets_view_workspace_exclusive(view->workspace, view);
	if (auto_focus && special != NULL) {
		if (special->mode_by_client) {
			if (!explicit_focus) {
				auto_focus = false;
			}
		} else {
			// User-toggled fullscreen/maximize yields to the new
			// window
			sweets_view_set_mode(special, SWEETS_VIEW_NORMAL);
		}
	}
	if (auto_focus) {
		sweets_view_focus(view);
	}

	if (auto_focus && compositor->config->pointer_follow_new_window &&
		view->workspace != NULL &&
		wl_list_length(&view->workspace->views) > 1) {
		sweets_cursor_warp_to_view_center(compositor->seat, view);
	}

	if (rule.has_fullscreen && rule.fullscreen) {
		sweets_view_set_fullscreen(view, true);
	} else if (rule.has_maximized && rule.maximized) {
		sweets_view_set_mode(view, SWEETS_VIEW_MAXIMIZED);
	}
}

void sweets_view_map_common(struct sweets_view *view) {
	if (view->workspace == NULL) {
		sweets_view_place_mapped(view);
	}

	const char *app_id = sweets_view_app_id(view);
	wlr_log(WLR_INFO, "view mapped: %s", app_id ? app_id : "(no app-id)");
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	sweets_ipc_emit(view->compositor, SWEETS_IPC_EVENT_VIEW);
}

void sweets_view_unmap_common(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	struct sweets_workspace *workspace = view->workspace;
	sweets_ws_slide_prepare_view_mutation(view);
	bool was_visible = sweets_workspace_is_visible(workspace);
	bool was_focused = sweets_view_focused(compositor) == view;
	struct sweets_view *focus_target =
		was_focused && workspace != NULL
			? sweets_view_workspace_mru(workspace, view)
			: NULL;

	// Stop an in-flight drag before the view leaves the layout
	sweets_resize_grab_abort(compositor);
	sweets_grab_cancel_view(compositor->seat, view);
	sweets_layout_cover_forget_view(view);
	sweets_mode_cover_forget_view(view);
	// An unmap is a close on screen, so both snapshot paths fade
	if (!view->close_requested && was_visible && !view->floating &&
		!view->minimized && view->mode == SWEETS_VIEW_NORMAL) {
		sweets_view_snapshot_vacated_slot(view, workspace, true);
	}
	sweets_close_snapshot_detach(view, workspace, true);

	// Leave any tabbed group before unlinking from the workspace
	sweets_group_remove(view);
	wl_list_remove(&view->link);
	wl_list_init(&view->link);
	view->workspace = NULL;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	view->revealed = false;
	sweets_anim_open_forget(view);
	sweets_anim_move_forget(view);
	sweets_txn_forget_view(view);

	// A minimized window never holds focus, so closing it must not refocus
	if (was_focused && workspace != NULL && was_visible &&
		!view->minimized && !sweets_session_lock_active(compositor)) {
		if (focus_target != NULL &&
			sweets_view_accepts_auto_focus(focus_target)) {
			const char *app_id = sweets_view_app_id(view);
			sweets_trace_focus("unmap refocus app=%s",
				app_id != NULL ? app_id : "(none)");
			sweets_view_focus(focus_target);
		} else {
			wlr_seat_keyboard_notify_clear_focus(
				compositor->seat->wlr_seat);
			sweets_ime_set_focus(compositor->seat, NULL);
		}
	}

	sweets_layout_arrange(compositor);
	sweets_special_workspace_view_unmapped(compositor, workspace);
	sweets_close_snapshots_maybe_finish(compositor, workspace);

	sweets_cursor_refresh_focus(compositor->seat);

	sweets_ipc_emit(compositor, SWEETS_IPC_EVENT_VIEW);
}
