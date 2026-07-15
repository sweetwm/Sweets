#include "shell/view/transaction_engine.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "anim/layout/cover.h"
#include "anim/view/mode_cover.h"
#include "anim/view/move.h"
#include "anim/view/move_mask.h"
#include "anim/view/open.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "layout/layout.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/tabbar.h"
#include "shell/view/close.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_TXN_TIMEOUT_MS 200
#define SWEETS_TXN_FIRST_REVEAL_TIMEOUT_MS 1000
#define SWEETS_TXN_MAX_WORKSPACES 16

static bool needs_resize(struct sweets_view *view) {
	return view->pending_w != view->tile_w ||
	       view->pending_h != view->tile_h;
}

static bool view_occluded(struct sweets_view *view) {
	return view->revealed && !view->scene_tree->node.enabled;
}

static bool cover_vacating(struct sweets_view *view) {
	if (view->workspace == NULL) {
		return false;
	}
	struct sweets_view *other;
	wl_list_for_each (other, &view->workspace->views, link) {
		if (other->vacating_cover) {
			return true;
		}
	}
	return false;
}

static bool stays_occluded(struct sweets_view *view) {
	struct sweets_seat *seat = view->compositor->seat;
	return seat != NULL && seat->grab.mode == SWEETS_GRAB_RESIZE;
}

static bool move_anim_eligible(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	struct sweets_seat *seat = compositor->seat;
	bool grabbed = seat != NULL && seat->grab.view == view &&
		       seat->grab.mode != SWEETS_GRAB_NONE;
	return view->revealed && !view->floating && !view->slide_animating &&
	       view->depart_ws == NULL && !grabbed &&
	       !sweets_mode_cover_owns_view(view);
}

static bool settled_in_slot(struct sweets_view *view) {
	return view->revealed && view->pending_x == view->scene_tree->node.x &&
	       view->pending_y == view->scene_tree->node.y &&
	       view->pending_w == view->tile_w &&
	       view->pending_h == view->tile_h;
}

static bool target_differs(
	struct sweets_view *view, int x, int y, int w, int h) {
	return x != view->pending_x || y != view->pending_y ||
	       w != view->pending_w || h != view->pending_h;
}

static void clear_departure(struct sweets_view *view) {
	if (view->depart_ws != NULL) {
		view->depart_ws->relayout_pending = false;
		view->depart_ws = NULL;
	}
}

static void join(struct sweets_view *view) {
	view->txn_member = true;
	view->txn_in_round = false;
	view->txn_configured = false;
	view->txn_ready = false;
	view->txn_late_reveal = false;
	view->txn_suppress_move_anim = false;
	view->txn_reveal_handoff = false;
	view->txn_next_dirty = false;
	wl_list_insert(&view->compositor->txn_views, &view->txn_link);
}

void sweets_txn_stage(struct sweets_view *view, int x, int y, int w, int h) {
	struct sweets_compositor *compositor = view->compositor;
	bool suppress_move_anim = sweets_grab_resizing(compositor);

	if (compositor->txn_active) {
		if (!view->txn_member) {
			join(view);
		}
		view->txn_suppress_move_anim |= suppress_move_anim;
		view->txn_next_dirty = target_differs(view, x, y, w, h);
		view->txn_next_x = x;
		view->txn_next_y = y;
		view->txn_next_w = w;
		view->txn_next_h = h;
		return;
	}

	bool changed = target_differs(view, x, y, w, h);
	view->pending_x = x;
	view->pending_y = y;
	view->pending_w = w;
	view->pending_h = h;
	if (changed) {
		view->txn_configured = false;
		view->txn_ready = false;
	}
	if (view->txn_member) {
		view->txn_suppress_move_anim |= suppress_move_anim;
		return;
	}
	if (settled_in_slot(view)) {
		return;
	}
	join(view);
	view->txn_suppress_move_anim = suppress_move_anim;
}

static void send_configure(struct sweets_view *view) {
	int border = sweets_border_width(view);
	struct wlr_box box = {
		.x = view->pending_x + border,
		.y = view->pending_y + border,
		.width = view->pending_w,
		.height = view->pending_h,
	};
	view->txn_serial = sweets_view_configure(view, box);
	view->txn_configured = true;
	view->pending_dirty = true;
}

static void add_workspace(struct sweets_workspace **list, int *count,
	struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	for (int i = 0; i < *count; i++) {
		if (list[i] == workspace) {
			return;
		}
	}
	if (*count < SWEETS_TXN_MAX_WORKSPACES) {
		list[(*count)++] = workspace;
	}
}

static void txn_apply(struct sweets_compositor *compositor) {
	if (compositor->txn_timer != NULL) {
		wl_event_source_timer_update(compositor->txn_timer, -1);
	}

	struct sweets_workspace *workspaces[SWEETS_TXN_MAX_WORKSPACES];
	int workspace_count = 0;

	// Land every view in this round in the same frame
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (!view->txn_in_round) {
			continue;
		}
		bool anim = view->txn_ready &&
			    move_anim_eligible(compositor, view) &&
			    !view->txn_suppress_move_anim;
		bool was_hold = view->move_anim_active &&
				view->move_anim_target_occluded;
		bool now_occluded = anim && view->scene_tree->node.enabled &&
				    sweets_layout_view_target_occluded(view);
		view->txn_reveal_handoff = was_hold && !now_occluded &&
					   !view->move_anim_partition_reverse &&
					   !view->move_anim_partition_underlay;
		view->move_anim_target_occluded = now_occluded;
	}
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (!view->txn_in_round) {
			continue;
		}
		add_workspace(workspaces, &workspace_count, view->workspace);
		add_workspace(workspaces, &workspace_count, view->depart_ws);
		bool content_ready = view->txn_ready;
		bool anim = content_ready &&
			    move_anim_eligible(compositor, view) &&
			    !view->txn_suppress_move_anim;
		int old_x = view->scene_tree->node.x;
		int old_y = view->scene_tree->node.y;
		int old_w = view->tile_w;
		int old_h = view->tile_h;
		struct wlr_box mode_start;
		if (sweets_mode_cover_start_box(view, &mode_start)) {
			old_x = mode_start.x;
			old_y = mode_start.y;
			old_w = mode_start.width;
			old_h = mode_start.height;
		}
		sweets_layout_commit_geometry(view, view->pending_x,
			view->pending_y, view->pending_w, view->pending_h);
		view->pending_dirty = !content_ready;
		view->txn_configured = false;
		view->txn_ready = false;
		if (view->txn_reveal_handoff) {
			sweets_anim_move_forget(view);
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, false);
		} else if (anim && !view->move_anim_partition_underlay) {
			sweets_anim_move_begin(
				view, old_x, old_y, old_w, old_h);
		}
		if (!content_ready && sweets_view_has_saved_buffer(view)) {
			view->txn_late_reveal = true;
			sweets_view_clip_saved_buffer(
				view, view->pending_w, view->pending_h);
		} else if (!view->move_anim_active &&
			   !view->move_anim_stationary_underlay) {
			sweets_view_remove_saved_buffer(view);
		}
	}
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (!view->txn_in_round) {
			continue;
		}
		if (view->move_anim_partition_underlay) {
			sweets_anim_move_begin_layout_underlay(view);
		}
		// Mode cover owns reverse reveal and snapshot timing
		if (!view->scene_tree->node.enabled &&
			!sweets_mode_cover_owns_view(view)) {
			sweets_anim_open_begin_layout_reveal(view);
		}
		sweets_anim_move_apply_target_mask(view);
		view->txn_reveal_handoff = false;
		view->txn_in_round = false;
	}
	struct sweets_view *tmp;
	wl_list_for_each_safe (view, tmp, &compositor->txn_views, txn_link) {
		if (view->txn_next_dirty) {
			view->pending_x = view->txn_next_x;
			view->pending_y = view->txn_next_y;
			view->pending_w = view->txn_next_w;
			view->pending_h = view->txn_next_h;
			view->txn_next_dirty = false;
			view->txn_configured = false;
			view->txn_ready = false;
			continue;
		}
		wl_list_remove(&view->txn_link);
		view->txn_member = false;
		view->txn_suppress_move_anim = false;
		clear_departure(view);
	}
	compositor->txn_active = false;

	for (int i = 0; i < workspace_count; i++) {
		sweets_layout_cover_capture_staged(workspaces[i]);
		sweets_mode_cover_capture_staged(workspaces[i]);
		sweets_layout_apply_occlusion(workspaces[i]);
		sweets_mode_cover_maybe_finish(workspaces[i]);
		sweets_tabbar_settle(workspaces[i]);
		sweets_close_snapshots_maybe_finish(compositor, workspaces[i]);
	}
	for (int i = 0; i < workspace_count; i++) {
		bool output_seen = false;
		for (int j = 0; j < i; j++) {
			if (workspaces[j]->output == workspaces[i]->output) {
				output_seen = true;
				break;
			}
		}
		if (!output_seen) {
			sweets_ws_slide_reapply(workspaces[i]->output);
			sweets_output_schedule_frame(workspaces[i]->output);
		}
	}
	sweets_trace_reveal("txn apply workspaces=%d", workspace_count);

	// Anything still queued starts the next round
	if (!wl_list_empty(&compositor->txn_views)) {
		sweets_txn_commit(compositor);
		return;
	}

	if (compositor->seat != NULL &&
		compositor->seat->grab.mode == SWEETS_GRAB_NONE) {
		sweets_cursor_refresh_focus(compositor->seat);
	}
}

static bool round_ready(struct sweets_compositor *compositor) {
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (view->txn_in_round && !view->txn_ready) {
			return false;
		}
	}
	return true;
}

static void supersede_close_for_first_reveals(
	struct sweets_compositor *compositor) {
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (view->revealed || view->workspace == NULL ||
			!sweets_close_snapshots_active(
				compositor, view->workspace)) {
			continue;
		}
		sweets_anim_move_finish_workspace(view->workspace);
		sweets_close_snapshots_supersede(compositor, view->workspace);
	}
}

static int handle_timeout(void *data) {
	struct sweets_compositor *compositor = data;
	wlr_log(WLR_DEBUG, "layout transaction timed out");
	txn_apply(compositor);
	return 0;
}

void sweets_txn_commit(struct sweets_compositor *compositor) {
	// A round in flight owns the cycle; it re-commits queued targets on
	// apply
	if (compositor->txn_active || wl_list_empty(&compositor->txn_views)) {
		return;
	}
	supersede_close_for_first_reveals(compositor);

	size_t waiting = 0;
	bool first_reveal = false;
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		view->txn_in_round = true;
		view->txn_ready = false;
		// Never freeze a partial first-open mask into the next layout
		if (view->revealed && view->open_anim_active) {
			sweets_anim_open_forget(view);
		}
		if ((view->move_anim_partition_reverse ||
			    view->move_anim_partition_underlay) &&
			!sweets_view_has_saved_buffer(view)) {
			sweets_view_save_hidden_buffer(view);
		}
		if (!needs_resize(view)) {
			// Position-only: hold the move until apply, no client
			// wait
			view->txn_ready = true;
			view->pending_dirty = false;
			continue;
		}
		if (view_occluded(view)) {
			if (!view->txn_configured) {
				send_configure(view);
			}
			if (!stays_occluded(view) || cover_vacating(view)) {
				sweets_view_send_frame_done(view);
				waiting++;
				continue;
			}
			view->txn_ready = true;
			continue;
		}
		if (view->revealed && !sweets_view_has_saved_buffer(view)) {
			sweets_view_save_buffer(view);
		}
		if (!view->revealed) {
			first_reveal = true;
		}
		if (!view->txn_configured) {
			send_configure(view);
			sweets_view_send_frame_done(view);
		}
		waiting++;
	}

	compositor->txn_active = true;
	if (waiting == 0) {
		txn_apply(compositor);
		return;
	}

	int timeout_ms = first_reveal ? SWEETS_TXN_FIRST_REVEAL_TIMEOUT_MS
				      : SWEETS_TXN_TIMEOUT_MS;
	if (compositor->txn_timer == NULL) {
		compositor->txn_timer = wl_event_loop_add_timer(
			compositor->event_loop, handle_timeout, compositor);
	}
	if (compositor->txn_timer == NULL ||
		wl_event_source_timer_update(
			compositor->txn_timer, timeout_ms) < 0) {
		wlr_log(WLR_ERROR, "failed to arm layout transaction timer");
		txn_apply(compositor);
	}
}

static bool reached_target(struct sweets_view *view) {
	if (view->xdg_toplevel != NULL) {
		struct wlr_xdg_surface *surface = view->xdg_toplevel->base;
		struct wlr_box geometry = surface->geometry;
		return surface->current.configure_serial == view->txn_serial &&
		       geometry.width >= view->pending_w &&
		       geometry.height >= view->pending_h;
	}
	struct wlr_box geometry = sweets_view_geometry(view);
	return geometry.width >= view->pending_w &&
	       geometry.height >= view->pending_h;
}

bool sweets_txn_notify_ready(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	if (view->txn_late_reveal) {
		if (reached_target(view)) {
			view->txn_late_reveal = false;
			view->pending_dirty = false;
			sweets_anim_move_finish_late_reveal(view);
			sweets_trace_reveal(
				"txn late reveal view=%p", (void *)view);
		} else {
			sweets_view_send_frame_done(view);
		}
		return true;
	}
	if (!compositor->txn_active || !view->txn_member) {
		return false;
	}
	if (view->txn_in_round && !view->txn_ready) {
		if (reached_target(view)) {
			view->txn_ready = true;
			view->pending_dirty = false;
		} else {
			// Keep a frozen client committing until its buffer
			// lands
			sweets_view_send_frame_done(view);
		}
		if (round_ready(compositor)) {
			txn_apply(compositor);
		}
	}
	return true;
}

void sweets_txn_forget_view(struct sweets_view *view) {
	if (!view->txn_member) {
		view->pending_dirty = false;
		if (view->txn_late_reveal) {
			view->txn_late_reveal = false;
			sweets_view_remove_saved_buffer(view);
		}
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	bool was_in_round = view->txn_in_round;
	wl_list_remove(&view->txn_link);
	view->txn_member = false;
	view->txn_in_round = false;
	view->txn_configured = false;
	view->txn_ready = false;
	view->txn_late_reveal = false;
	view->txn_suppress_move_anim = false;
	view->txn_reveal_handoff = false;
	view->txn_next_dirty = false;
	view->pending_dirty = false;
	clear_departure(view);
	sweets_view_remove_saved_buffer(view);

	// Removing the last waiter must not strand the round
	if (compositor->txn_active && wl_list_empty(&compositor->txn_views)) {
		if (compositor->txn_timer != NULL) {
			wl_event_source_timer_update(compositor->txn_timer, -1);
		}
		compositor->txn_active = false;
		return;
	}
	if (was_in_round && compositor->txn_active && round_ready(compositor)) {
		txn_apply(compositor);
	}
}

void sweets_txn_destroy(struct sweets_compositor *compositor) {
	struct sweets_view *view, *tmp;
	wl_list_for_each_safe (view, tmp, &compositor->txn_views, txn_link) {
		wl_list_remove(&view->txn_link);
		view->txn_member = false;
		view->txn_in_round = false;
		view->txn_configured = false;
		view->txn_ready = false;
		view->txn_late_reveal = false;
		view->txn_suppress_move_anim = false;
		view->txn_reveal_handoff = false;
		view->txn_next_dirty = false;
		view->pending_dirty = false;
		clear_departure(view);
	}
	if (compositor->txn_timer != NULL) {
		wl_event_source_remove(compositor->txn_timer);
		compositor->txn_timer = NULL;
	}
	compositor->txn_active = false;
}
