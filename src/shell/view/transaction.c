#include "shell/view/transaction.h"

#include <string.h>
#include <time.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "layout/layout.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_FIRST_REVEAL_FAST_MS 20.0
#define SWEETS_FIRST_REVEAL_TIMEOUT_MS 120
#define SWEETS_ALACRITTY_REVEAL_COMMITS 4

struct frame_done_data {
	struct timespec when;
	bool sent;
};

static void send_frame_done_iterator(
	struct wlr_scene_buffer *scene_buffer, int sx, int sy, void *data) {
	struct frame_done_data *frame = data;
	struct wlr_scene_surface *scene_surface =
		wlr_scene_surface_try_from_buffer(scene_buffer);
	if (scene_surface == NULL) {
		return;
	}
	if (wl_list_empty(
		    &scene_surface->surface->current.frame_callback_list)) {
		return;
	}
	wlr_surface_send_frame_done(scene_surface->surface, &frame->when);
	frame->sent = true;
}

static bool send_hidden_frame_done(struct sweets_view *view) {
	struct frame_done_data frame = {0};
	clock_gettime(CLOCK_MONOTONIC, &frame.when);
	wlr_scene_node_for_each_buffer(
		&view->surface_tree->node, send_frame_done_iterator, &frame);
	return frame.sent;
}

static bool app_id_is_alacritty(const char *app_id) {
	return app_id != NULL && (strcmp(app_id, "Alacritty") == 0 ||
					 strcmp(app_id, "alacritty") == 0);
}

// Slow first commits get staged for one stable reveal
static bool should_stage_first_reveal(
	struct sweets_view *view, double elapsed_ms, const char **reason) {
	if (app_id_is_alacritty(view->xdg_toplevel->app_id)) {
		*reason = "alacritty";
		return true;
	}
	if (elapsed_ms >= SWEETS_FIRST_REVEAL_FAST_MS) {
		*reason = "slow";
		return true;
	}
	*reason = "fast";
	return false;
}

static bool should_hold_waiting_reveal(
	struct sweets_view *view, const char **reason) {
	if (app_id_is_alacritty(view->xdg_toplevel->app_id) &&
		view->transaction_commits < SWEETS_ALACRITTY_REVEAL_COMMITS) {
		*reason = "alacritty";
		return true;
	}
	*reason = "ready";
	return false;
}

static int handle_timeout(void *data) {
	struct sweets_view *view = data;
	sweets_trace_reveal("view=%p first-reveal-timeout", (void *)view);
	sweets_transaction_apply_pending(view);
	return 0;
}

// Reveal siblings and the new view in the same visible frame
void sweets_transaction_apply_staged_layout(struct sweets_view *revealing) {
	if (revealing->workspace == NULL) {
		return;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &revealing->workspace->views, link) {
		if (view == revealing || !view->revealed ||
			!view->staged_dirty) {
			continue;
		}
		sweets_trace_reveal(
			"view=%p apply-staged-layout", (void *)view);
		sweets_layout_stage_geometry(view, view->staged_x,
			view->staged_y, view->staged_w, view->staged_h);
		view->staged_dirty = false;
	}
}

static void sync_visible_focus_borders(struct sweets_view *revealing) {
	if (revealing->workspace == NULL) {
		return;
	}
	struct sweets_view *focused =
		sweets_view_focused(revealing->compositor);
	struct sweets_view *view;
	wl_list_for_each (view, &revealing->workspace->views, link) {
		if (!view->revealed) {
			continue;
		}
		sweets_border_set_focused(view, view == focused);
	}
}

bool sweets_transaction_defer_first_reveal(struct sweets_view *view) {
	if (view->revealed) {
		return false;
	}
	// Hidden clients still need frame callbacks to keep committing
	if (view->transaction_waiting) {
		view->transaction_commits++;
		const char *reason = NULL;
		if (!should_hold_waiting_reveal(view, &reason)) {
			return false;
		}
		if (!send_hidden_frame_done(view)) {
			return false;
		}
		sweets_trace_reveal(
			"view=%p hold-first-reveal reason=%s commits=%u",
			(void *)view, reason, view->transaction_commits);
		return true;
	}

	double elapsed_ms = sweets_timer_elapsed_ms(&view->created_at);
	const char *reason = NULL;
	if (!should_stage_first_reveal(view, elapsed_ms, &reason)) {
		sweets_trace_reveal("view=%p first-reveal-immediate reason=%s "
				    "elapsed=%.1fms",
			(void *)view, reason, elapsed_ms);
		return false;
	}
	if (!send_hidden_frame_done(view)) {
		sweets_trace_reveal(
			"view=%p first-reveal-no-frame-callback reason=%s "
			"elapsed=%.1fms",
			(void *)view, reason, elapsed_ms);
		return false;
	}

	if (view->transaction_timer == NULL) {
		view->transaction_timer = wl_event_loop_add_timer(
			view->compositor->event_loop, handle_timeout, view);
		if (view->transaction_timer == NULL) {
			wlr_log(WLR_ERROR,
				"failed to create first-reveal timer");
			return false;
		}
	}
	if (wl_event_source_timer_update(view->transaction_timer,
		    SWEETS_FIRST_REVEAL_TIMEOUT_MS) < 0) {
		wlr_log(WLR_ERROR, "failed to arm first-reveal timer");
		return false;
	}

	view->transaction_waiting = true;
	view->transaction_commits = 0;
	sweets_trace_reveal("view=%p defer-first-reveal reason=%s "
			    "elapsed=%.1fms timeout=%dms",
		(void *)view, reason, elapsed_ms,
		SWEETS_FIRST_REVEAL_TIMEOUT_MS);
	return true;
}

void sweets_transaction_apply_pending(struct sweets_view *view) {
	bool first_reveal = !view->revealed;
	sweets_transaction_cancel(view);
	if (!view->pending_dirty) {
		return;
	}
	if (first_reveal) {
		sweets_transaction_apply_staged_layout(view);
	}
	sweets_layout_commit_geometry(view, view->pending_x, view->pending_y,
		view->pending_w, view->pending_h);
	view->pending_dirty = false;
	sweets_close_snapshots_maybe_finish(view->compositor, view->workspace);
	if (first_reveal) {
		sync_visible_focus_borders(view);
		sweets_layout_arrange(view->compositor);
	}
	// A cover that just grew or shrank changes which siblings are occluded
	sweets_layout_apply_occlusion(view->workspace);
}

void sweets_transaction_cancel(struct sweets_view *view) {
	if (view->transaction_timer != NULL) {
		wl_event_source_timer_update(view->transaction_timer, -1);
	}
	view->transaction_waiting = false;
	view->transaction_commits = 0;
}

void sweets_transaction_destroy(struct sweets_view *view) {
	if (view->transaction_timer != NULL) {
		wl_event_source_remove(view->transaction_timer);
		view->transaction_timer = NULL;
	}
	view->transaction_waiting = false;
	view->transaction_commits = 0;
}
