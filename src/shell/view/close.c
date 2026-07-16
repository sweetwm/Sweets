#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "anim/reveal_geometry.h"
#include "anim/view/close.h"
#include "anim/view/move.h"
#include "anim/view/open.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "input/seat/grab.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "shell/view/close.h"
#include "shell/view/close_focus.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_CLOSE_SNAPSHOT_TIMEOUT_MS 250
#define SWEETS_CLOSE_CANDIDATE_TIMEOUT_MS 750
#define SWEETS_CLOSE_SETTLE_TIMEOUT_MS 180

// Detached snapshots outlive the closing view while layout settles
struct close_snapshot {
	struct wl_list link;
	struct sweets_compositor *compositor;
	struct sweets_workspace *workspace;
	struct wlr_scene_tree *tree;
	struct wl_event_source *timer;
	struct wlr_box box;
	struct wlr_box bounds;
	struct sweets_close_fade fade;
};

static void destroy_detached_snapshot(struct close_snapshot *snapshot) {
	wl_list_remove(&snapshot->link);
	if (snapshot->timer != NULL) {
		wl_event_source_remove(snapshot->timer);
	}
	if (snapshot->tree != NULL) {
		wlr_scene_node_destroy(&snapshot->tree->node);
	}
	free(snapshot);
}

static void finish_detached_snapshot(struct close_snapshot *snapshot) {
	struct sweets_workspace *workspace = snapshot->workspace;
	destroy_detached_snapshot(snapshot);
	sweets_view_sync_focus_borders(workspace);
}

static int handle_detached_snapshot_timeout(void *data) {
	struct close_snapshot *snapshot = data;
	sweets_trace_reveal("close-snapshot=%p timeout", (void *)snapshot);
	finish_detached_snapshot(snapshot);
	return 0;
}

static void clear_close_snapshot(struct sweets_view *view, bool restore_live) {
	if (view->close_snapshot != NULL) {
		wlr_scene_node_destroy(&view->close_snapshot->node);
		view->close_snapshot = NULL;
	}
	if (view->close_snapshot_timer != NULL) {
		wl_event_source_timer_update(view->close_snapshot_timer, -1);
	}
	if (restore_live && view->workspace != NULL && view->revealed) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
		view->close_requested = false;
	}
}

static int handle_close_snapshot_timeout(void *data) {
	struct sweets_view *view = data;
	struct sweets_workspace *workspace = view->workspace;
	clear_close_snapshot(view, true);
	sweets_view_sync_focus_borders(workspace);
	return 0;
}

static bool arm_view_snapshot_timer(struct sweets_view *view, int timeout_ms) {
	if (view->close_snapshot_timer == NULL) {
		view->close_snapshot_timer =
			wl_event_loop_add_timer(view->compositor->event_loop,
				handle_close_snapshot_timeout, view);
	}
	if (view->close_snapshot_timer == NULL) {
		wlr_log(WLR_ERROR, "failed to create close snapshot timer");
		clear_close_snapshot(view, true);
		return false;
	}
	wl_event_source_timer_update(view->close_snapshot_timer, timeout_ms);
	return true;
}

void sweets_view_prepare_close_snapshot(struct sweets_view *view) {
	if (view == NULL || view->close_requested || !view->revealed ||
		!view->scene_tree->node.enabled ||
		view->close_snapshot != NULL) {
		return;
	}
	if (view->open_anim.active) {
		sweets_anim_open_forget(view);
	}
	view->close_snapshot = sweets_scene_snapshot(
		&view->scene_tree->node, view->scene_tree->node.parent);
	if (view->close_snapshot == NULL) {
		return;
	}
	wlr_scene_node_set_enabled(&view->close_snapshot->node, false);
	if (arm_view_snapshot_timer(view, SWEETS_CLOSE_CANDIDATE_TIMEOUT_MS)) {
		sweets_trace_reveal("view=%p close-candidate", (void *)view);
	}
}

void sweets_view_close(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	bool first_request = !view->close_requested;
	if (first_request && view->workspace != NULL) {
		sweets_anim_move_finish_workspace(view->workspace);
	}
	if (first_request && view->open_anim.active) {
		sweets_anim_open_forget(view);
	}
	struct sweets_close_focus_plan focus = sweets_close_focus_prepare(view);

	sweets_resize_grab_abort(compositor);
	if (first_request && view->revealed && view->scene_tree->node.enabled) {
		if (view->close_snapshot == NULL) {
			// Snapshot into the view's own layer
			view->close_snapshot =
				sweets_scene_snapshot(&view->scene_tree->node,
					view->scene_tree->node.parent);
		}
		if (view->close_snapshot != NULL) {
			wlr_scene_node_set_enabled(
				&view->close_snapshot->node, true);
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, false);
			sweets_trace_reveal(
				"view=%p close-snapshot", (void *)view);
			arm_view_snapshot_timer(
				view, SWEETS_CLOSE_SNAPSHOT_TIMEOUT_MS);
		}
	}
	if (focus.defer_border && view->close_snapshot == NULL) {
		focus.defer_border = false;
	}
	view->close_requested = true;
	sweets_close_focus_apply(compositor, focus);
	sweets_view_send_close(view);
}

// Layout changes must land before detached snapshots disappear
static bool workspace_has_pending_layout(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return false;
	}

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->pending_dirty || view->txn.member ||
			view->move_anim.active) {
			return true;
		}
	}
	return false;
}

void sweets_close_snapshot_detach(struct sweets_view *view,
	struct sweets_workspace *workspace, bool fade) {
	if (view == NULL || view->close_snapshot == NULL) {
		return;
	}

	struct close_snapshot *snapshot = calloc(1, sizeof(*snapshot));
	if (snapshot == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate close snapshot");
		wlr_scene_node_destroy(&view->close_snapshot->node);
		view->close_snapshot = NULL;
		return;
	}

	if (view->close_snapshot_timer != NULL) {
		wl_event_source_remove(view->close_snapshot_timer);
		view->close_snapshot_timer = NULL;
	}

	// Transfer ownership out of the view before it unmaps
	snapshot->compositor = view->compositor;
	snapshot->workspace = workspace;
	snapshot->tree = view->close_snapshot;
	int border = sweets_border_width(view);
	int content_w = view->tile_w;
	int content_h = view->tile_h;
	if (content_w <= 0 || content_h <= 0) {
		sweets_border_content_size(view, &content_w, &content_h);
	}
	snapshot->box = (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = content_w + 2 * border,
		.height = content_h + 2 * border,
	};
	snapshot->bounds = snapshot->box;
	if (workspace != NULL && workspace->output != NULL) {
		struct wlr_box output_box;
		wlr_output_layout_get_box(view->compositor->output_layout,
			workspace->output->wlr_output, &output_box);
		if (!wlr_box_intersection(
			    &snapshot->bounds, &snapshot->box, &output_box)) {
			snapshot->bounds = (struct wlr_box){0};
		}
	}
	view->close_snapshot = NULL;
	// Detached snapshots live globally, so pin them to their source output
	sweets_scene_snapshot_set_clip(snapshot->tree, &snapshot->bounds);
	wlr_scene_node_set_enabled(&snapshot->tree->node, true);
	wl_list_insert(&view->compositor->close_snapshots, &snapshot->link);

	snapshot->timer = wl_event_loop_add_timer(view->compositor->event_loop,
		handle_detached_snapshot_timeout, snapshot);
	if (snapshot->timer == NULL) {
		wlr_log(WLR_ERROR, "failed to create detached close snapshot "
				   "timer");
		destroy_detached_snapshot(snapshot);
		return;
	}
	int timeout_ms = SWEETS_CLOSE_SETTLE_TIMEOUT_MS;
	const struct sweets_config *config = view->compositor->config;
	if (config->anim_enabled && config->anim_window_move_enabled) {
		timeout_ms += config->anim_window_move_ms + 250;
	}
	if (fade) {
		sweets_anim_close_begin(&snapshot->fade, config);
	}
	if (snapshot->fade.active) {
		// The timer is only the safety net; the fade must finish first
		int fade_timeout = snapshot->fade.duration_ms + 250;
		if (fade_timeout > timeout_ms) {
			timeout_ms = fade_timeout;
		}
		if (workspace != NULL && workspace->output != NULL) {
			wlr_output_schedule_frame(
				workspace->output->wlr_output);
		}
		sweets_trace_reveal("close-fade begin dur=%dms",
			snapshot->fade.duration_ms);
	}
	wl_event_source_timer_update(snapshot->timer, timeout_ms);
	sweets_trace_reveal("close-snapshot=%p detach workspace=%p",
		(void *)snapshot, (void *)workspace);
}

void sweets_view_snapshot_vacated_slot(struct sweets_view *view,
	struct sweets_workspace *workspace, bool fade) {
	if (view == NULL || workspace == NULL || !view->revealed ||
		!view->scene_tree->node.enabled ||
		view->close_snapshot != NULL) {
		return;
	}

	view->close_snapshot = sweets_scene_snapshot(
		&view->scene_tree->node, view->scene_tree->node.parent);
	if (view->close_snapshot == NULL) {
		return;
	}
	sweets_close_snapshot_detach(view, workspace, fade);
}

void sweets_close_snapshots_maybe_finish(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (compositor == NULL || workspace_has_pending_layout(workspace)) {
		return;
	}

	struct close_snapshot *snapshot, *tmp;
	bool finished = false;
	wl_list_for_each_safe (
		snapshot, tmp, &compositor->close_snapshots, link) {
		if (snapshot->workspace != workspace) {
			continue;
		}
		// A running fade owns the snapshot until it settles
		if (snapshot->fade.active) {
			continue;
		}
		sweets_trace_reveal(
			"close-snapshot=%p finish", (void *)snapshot);
		finish_detached_snapshot(snapshot);
		finished = true;
	}
	if (!finished) {
		sweets_view_sync_focus_borders(workspace);
	}
}

void sweets_close_snapshots_supersede(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (compositor == NULL || workspace == NULL) {
		return;
	}
	struct close_snapshot *snapshot, *tmp;
	wl_list_for_each_safe (
		snapshot, tmp, &compositor->close_snapshots, link) {
		if (snapshot->workspace != workspace) {
			continue;
		}
		sweets_trace_reveal(
			"close-snapshot=%p supersede", (void *)snapshot);
		finish_detached_snapshot(snapshot);
	}
}

bool sweets_close_snapshots_active(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (compositor == NULL || workspace == NULL) {
		return false;
	}

	struct close_snapshot *snapshot;
	wl_list_for_each (snapshot, &compositor->close_snapshots, link) {
		if (snapshot->workspace == workspace) {
			return true;
		}
	}
	return false;
}

bool sweets_close_snapshots_block_occlusion(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (sweets_close_snapshots_active(compositor, workspace)) {
		return true;
	}
	if (workspace == NULL) {
		return false;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->close_requested && view->close_snapshot != NULL) {
			return true;
		}
	}
	return false;
}

bool sweets_close_snapshots_tick(struct sweets_output *output) {
	if (output == NULL) {
		return false;
	}
	bool any = false;
	struct close_snapshot *snapshot, *tmp;
	wl_list_for_each_safe (
		snapshot, tmp, &output->compositor->close_snapshots, link) {
		if (snapshot->workspace == NULL ||
			snapshot->workspace->output != output) {
			continue;
		}
		if (snapshot->fade.active) {
			if (!sweets_anim_close_tick(
				    &snapshot->fade, snapshot->tree)) {
				sweets_trace_reveal("close-fade settle "
						    "snapshot=%p",
					(void *)snapshot);
				finish_detached_snapshot(snapshot);
				continue;
			}
			any = true;
		}
		struct wlr_box visible = snapshot->bounds;
		struct sweets_view *view;
		wl_list_for_each (view, &snapshot->workspace->views, link) {
			if (!view->move_anim.active) {
				continue;
			}
			struct wlr_box blocker = sweets_reveal_blocker_with_gap(
				sweets_anim_move_visual_box(view),
				output->compositor->config->gap_inner);
			struct wlr_box overlap;
			if (!wlr_box_intersection(
				    &overlap, &visible, &blocker)) {
				continue;
			}
			if (!sweets_reveal_visible_box(
				    visible, blocker, &visible)) {
				visible = (struct wlr_box){0};
			}
		}
		sweets_scene_snapshot_set_clip(snapshot->tree, &visible);
	}
	return any;
}

void sweets_close_snapshots_destroy_all(struct sweets_compositor *compositor) {
	if (compositor == NULL) {
		return;
	}
	struct close_snapshot *snapshot, *tmp;
	wl_list_for_each_safe (
		snapshot, tmp, &compositor->close_snapshots, link) {
		destroy_detached_snapshot(snapshot);
	}
}
