#include "anim/view/mode_cover.h"

#include <stdlib.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout/cover_snapshot.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "layout/transition.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct sweets_mode_cover {
	struct sweets_cover_snapshot *snapshot;
	struct sweets_view *survivor;
	struct wlr_box start_box;
};

static bool snapshot_member(const struct sweets_view *view, const void *data) {
	(void)data;
	return view->mode_cover_member;
}

static void clear_members(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		view->mode_cover_member = false;
	}
}

static bool cover_enabled(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->workspace->output == NULL || view->workspace->special ||
		view->floating || !view->revealed || view->scene_tree == NULL ||
		!view->scene_tree->node.enabled ||
		!sweets_workspace_is_visible(view->workspace)) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	return config->anim_enabled && config->anim_window_move_enabled &&
	       config->anim_window_move_ms > 0;
}

static bool workspace_busy(struct sweets_workspace *workspace) {
	if (workspace->layout_cover != NULL ||
		workspace->layout_cover_sync_pending ||
		workspace->relayout_pending ||
		workspace->layout_transition.active) {
		return true;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->txn_member || view->move_anim_active) {
			return true;
		}
	}
	return false;
}

bool sweets_mode_cover_prepare_maximize(struct sweets_view *view) {
	if (!cover_enabled(view) || view->mode != SWEETS_VIEW_NORMAL) {
		return false;
	}
	struct sweets_workspace *workspace = view->workspace;
	if (workspace->mode_cover != NULL || workspace_busy(workspace)) {
		return false;
	}

	size_t members = 0;
	struct sweets_view *other;
	wl_list_for_each (other, &workspace->views, link) {
		bool member = other != view && other->scene_tree != NULL &&
			      other->scene_tree->node.enabled &&
			      other->revealed && !other->floating &&
			      !other->minimized && !other->close_requested &&
			      other->mode == SWEETS_VIEW_NORMAL;
		other->mode_cover_member = member;
		members += member ? 1 : 0;
	}
	if (members == 0) {
		clear_members(workspace);
		return false;
	}

	struct sweets_mode_cover *cover = calloc(1, sizeof(*cover));
	if (cover == NULL) {
		clear_members(workspace);
		return false;
	}
	cover->survivor = view;
	cover->start_box = (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = view->tile_w,
		.height = view->tile_h,
	};
	workspace->mode_cover = cover;
	struct sweets_view *survivors[] = {view};
	cover->snapshot = sweets_cover_snapshot_capture(
		workspace, survivors, 1, snapshot_member, cover);
	if (cover->snapshot == NULL) {
		workspace->mode_cover = NULL;
		clear_members(workspace);
		free(cover);
		return false;
	}
	sweets_trace_reveal("mode cover begin");
	return true;
}

void sweets_mode_cover_update(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->workspace->mode_cover == NULL) {
		return;
	}
	struct sweets_mode_cover *cover = view->workspace->mode_cover;
	if (cover->survivor == view) {
		sweets_cover_snapshot_update(cover->snapshot);
	}
}

bool sweets_mode_cover_start_box(
	const struct sweets_view *view, struct wlr_box *box) {
	if (view == NULL || box == NULL || view->workspace == NULL ||
		view->workspace->mode_cover == NULL ||
		view->workspace->mode_cover->survivor != view) {
		return false;
	}
	*box = view->workspace->mode_cover->start_box;
	return true;
}

bool sweets_mode_cover_owns_view(const struct sweets_view *view) {
	return view != NULL && view->workspace != NULL &&
	       view->workspace->mode_cover != NULL && view->mode_cover_member;
}

void sweets_mode_cover_finish(
	struct sweets_workspace *workspace, bool restore_members) {
	if (workspace == NULL || workspace->mode_cover == NULL) {
		return;
	}
	struct sweets_mode_cover *cover = workspace->mode_cover;
	workspace->mode_cover = NULL;
	if (restore_members) {
		sweets_cover_snapshot_restore_members(cover->snapshot);
	}
	sweets_cover_snapshot_destroy(cover->snapshot);
	clear_members(workspace);
	free(cover);
	sweets_trace_reveal("mode cover finish");
}

void sweets_mode_cover_maybe_finish(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->mode_cover == NULL) {
		return;
	}
	struct sweets_view *survivor = workspace->mode_cover->survivor;
	if (survivor->workspace != workspace ||
		survivor->mode != SWEETS_VIEW_MAXIMIZED) {
		sweets_mode_cover_finish(workspace, true);
		return;
	}
	if (survivor->move_anim_active || survivor->txn_member ||
		survivor->pending_dirty || survivor->txn_late_reveal) {
		return;
	}
	sweets_mode_cover_finish(workspace, false);
}

void sweets_mode_cover_forget_view(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	struct sweets_workspace *workspace = view->workspace;
	if (workspace->mode_cover != NULL &&
		workspace->mode_cover->survivor == view) {
		sweets_mode_cover_finish(workspace, true);
		return;
	}
	view->mode_cover_member = false;
}
