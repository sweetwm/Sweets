#include "anim/view/mode_cover.h"

#include <stdlib.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>

#include "anim/view/mode_cover_internal.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "layout/transition.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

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

static bool workspace_busy(struct sweets_workspace *workspace,
	const struct sweets_view *survivor, bool handoff) {
	if (workspace->layout_cover != NULL ||
		workspace->layout_cover_sync_pending ||
		workspace->relayout_pending ||
		workspace->layout_transition.active) {
		return true;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		bool owned = handoff &&
			     (view == survivor || view->mode_cover.member);
		if (!owned && (view->txn.member || view->move_anim.active)) {
			return true;
		}
	}
	return false;
}

static struct wlr_box visual_box(struct sweets_view *view) {
	return (struct wlr_box){
		.x = view->move_anim.active ? view->move_anim.cur_x
					    : view->scene_tree->node.x,
		.y = view->move_anim.active ? view->move_anim.cur_y
					    : view->scene_tree->node.y,
		.width = view->move_anim.active ? view->move_anim.cur_w
						: view->tile_w,
		.height = view->move_anim.active ? view->move_anim.cur_h
						 : view->tile_h,
	};
}

static struct wlr_box cover_bounds(struct sweets_view *view, bool fullscreen) {
	struct sweets_output *output = view->workspace->output;
	struct wlr_box bounds = output->usable_area;
	if (fullscreen && output->wlr_output != NULL &&
		view->compositor->output_layout != NULL) {
		wlr_output_layout_get_box(view->compositor->output_layout,
			output->wlr_output, &bounds);
	}
	return bounds;
}

static bool prepare(
	struct sweets_view *view, bool restore_members, bool include_floating) {
	if (!cover_enabled(view)) {
		return false;
	}
	struct sweets_workspace *workspace = view->workspace;
	bool handoff = workspace->mode_cover != NULL;
	struct wlr_box start_box = visual_box(view);
	if (workspace->mode_cover != NULL) {
		if (workspace->mode_cover->survivor != view) {
			return false;
		}
		if (!view->move_anim.active) {
			start_box = workspace->mode_cover->start_box;
		}
	}
	if (workspace_busy(workspace, view, handoff)) {
		return false;
	}
	if (handoff) {
		sweets_mode_cover_finish(workspace, true);
	}

	struct sweets_mode_cover *cover = calloc(1, sizeof(*cover));
	if (cover == NULL) {
		return false;
	}
	cover->workspace = workspace;
	cover->survivor = view;
	cover->start_box = start_box;
	cover->start_border = sweets_border_width(view);
	cover->bounds = cover_bounds(view, include_floating);
	sweets_timer_start(&cover->started_at);
	cover->restore_members = restore_members;
	cover->include_floating = include_floating;
	cover->capture_pending = restore_members;
	cover->layers[MODE_COVER_NORMAL] = (struct mode_cover_layer){
		.cover = cover,
	};
	cover->layers[MODE_COVER_FLOATING] = (struct mode_cover_layer){
		.cover = cover,
		.floating = true,
	};
	workspace->mode_cover = cover;

	if (!restore_members) {
		sweets_mode_cover_capture_source(cover);
	}
	sweets_trace_reveal(
		"mode cover begin %s", restore_members ? "restore" : "enter");
	return true;
}

bool sweets_mode_cover_prepare_enter(
	struct sweets_view *view, bool fullscreen) {
	return view != NULL && view->mode == SWEETS_VIEW_NORMAL &&
	       prepare(view, false, fullscreen);
}

bool sweets_mode_cover_prepare_restore(struct sweets_view *view) {
	return view != NULL &&
	       (view->mode == SWEETS_VIEW_MAXIMIZED ||
		       view->mode == SWEETS_VIEW_FULLSCREEN) &&
	       prepare(view, true, view->mode == SWEETS_VIEW_FULLSCREEN);
}

bool sweets_mode_cover_prepare_switch(
	struct sweets_view *view, bool fullscreen) {
	if (view == NULL ||
		(view->mode != SWEETS_VIEW_MAXIMIZED &&
			view->mode != SWEETS_VIEW_FULLSCREEN) ||
		(view->mode == SWEETS_VIEW_FULLSCREEN) == fullscreen ||
		!prepare(view, false, fullscreen)) {
		return false;
	}
	sweets_mode_cover_hold_tiled(view->workspace->mode_cover);
	return true;
}

void sweets_mode_cover_stage_destination(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->mode_cover == NULL) {
		return;
	}
	struct sweets_mode_cover *cover = workspace->mode_cover;
	if (!cover->restore_members || cover->destination_selected ||
		cover->survivor->mode != SWEETS_VIEW_NORMAL) {
		return;
	}
	sweets_mode_cover_select_destination(cover);
	cover->destination_selected = true;
}

void sweets_mode_cover_capture_staged(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->mode_cover == NULL ||
		!workspace->mode_cover->capture_pending) {
		return;
	}
	sweets_mode_cover_stage_destination(workspace);
	struct sweets_mode_cover *cover = workspace->mode_cover;
	cover->capture_pending = false;
	if (cover->survivor->workspace != workspace ||
		cover->survivor->mode != SWEETS_VIEW_NORMAL) {
		sweets_mode_cover_finish(workspace, true);
		return;
	}
	if (cover->destination_selected) {
		sweets_mode_cover_capture_destination(cover);
	}
	sweets_trace_reveal("mode cover capture destination");
}

void sweets_mode_cover_update(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->workspace->mode_cover == NULL ||
		view->workspace->mode_cover->survivor != view) {
		return;
	}
	sweets_mode_cover_update_layers(view->workspace->mode_cover);
}

bool sweets_mode_cover_start_box(
	const struct sweets_view *view, struct wlr_box *box) {
	if (view == NULL || box == NULL || view->workspace == NULL ||
		view->workspace->mode_cover == NULL ||
		view->workspace->mode_cover->survivor != view) {
		return false;
	}
	*box = view->workspace->mode_cover->start_box;
	int border_delta = view->workspace->mode_cover->start_border -
			   sweets_border_width((struct sweets_view *)view);
	box->width += 2 * border_delta;
	box->height += 2 * border_delta;
	return true;
}

bool sweets_mode_cover_move_started_at(
	const struct sweets_view *view, struct timespec *started_at) {
	if (view == NULL || started_at == NULL || view->workspace == NULL ||
		view->workspace->mode_cover == NULL ||
		view->workspace->mode_cover->survivor != view) {
		return false;
	}
	*started_at = view->workspace->mode_cover->started_at;
	return true;
}

bool sweets_mode_cover_can_reuse_source(
	struct sweets_view *view, int target_width, int target_height) {
	if (view == NULL || view->workspace == NULL ||
		view->workspace->mode_cover == NULL ||
		view->workspace->mode_cover->survivor != view) {
		return false;
	}
	const struct sweets_mode_cover *cover = view->workspace->mode_cover;
	int target_border = sweets_border_width(view);
	return cover->start_box.width + 2 * cover->start_border >=
		       target_width + 2 * target_border &&
	       cover->start_box.height + 2 * cover->start_border >=
		       target_height + 2 * target_border;
}

bool sweets_mode_cover_owns_view(const struct sweets_view *view) {
	return view != NULL && view->workspace != NULL &&
	       view->workspace->mode_cover != NULL && view->mode_cover.member;
}

void sweets_mode_cover_finish(
	struct sweets_workspace *workspace, bool restore_members) {
	if (workspace == NULL || workspace->mode_cover == NULL) {
		return;
	}
	struct sweets_mode_cover *cover = workspace->mode_cover;
	workspace->mode_cover = NULL;
	sweets_mode_cover_finish_layers(cover, restore_members);
	free(cover);
	sweets_trace_reveal("mode cover finish");
}

void sweets_mode_cover_maybe_finish(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->mode_cover == NULL) {
		return;
	}
	struct sweets_mode_cover *cover = workspace->mode_cover;
	struct sweets_view *survivor = cover->survivor;
	bool target_reached = cover->restore_members
				      ? survivor->mode == SWEETS_VIEW_NORMAL
				      : survivor->mode != SWEETS_VIEW_NORMAL;
	if (survivor->workspace != workspace || !target_reached) {
		sweets_mode_cover_finish(workspace, true);
		return;
	}
	if (cover->capture_pending || survivor->move_anim.active ||
		survivor->txn.member || survivor->pending_dirty ||
		survivor->txn.late_reveal) {
		return;
	}
	sweets_mode_cover_finish(workspace, cover->restore_members);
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
	view->mode_cover.member = false;
	view->mode_cover.snapshot_member = false;
}
