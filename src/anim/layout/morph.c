#include "anim/layout/morph.h"

#include <wlr/types/wlr_scene.h>

#include "anim/layout/cover.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct wlr_box visual_box(struct sweets_view *view) {
	if (view->move_anim.active) {
		return (struct wlr_box){
			.x = view->move_anim.cur_x,
			.y = view->move_anim.cur_y,
			.width = view->move_anim.cur_w,
			.height = view->move_anim.cur_h,
		};
	}
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = view->tile_w,
		.height = view->tile_h,
	};
}

void sweets_layout_morph_forget_view(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	view->move_anim.partition_fill = false;
	view->move_anim.partition_horizontal = false;
	view->move_anim.partition_reverse = false;
	view->move_anim.partition_underlay = false;
	view->move_anim.stationary_underlay = false;
}

static void clear_workspace(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		// Active rows keep filling while a reversing transaction waits
		if (!view->move_anim.active ||
			view->move_anim.partition_underlay) {
			sweets_layout_morph_forget_view(view);
		}
	}
}

static bool morph_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->revealed && view->scene_tree != NULL &&
	       view->scene_tree->node.enabled && !view->close_requested &&
	       !sweets_arrange_view_skips_tiling(compositor, view);
}

static bool shares_primary_slot(
	struct wlr_box a, struct wlr_box b, bool horizontal) {
	return horizontal ? a.x == b.x && a.width == b.width
			  : a.y == b.y && a.height == b.height;
}

void sweets_layout_morph_prepare(struct sweets_workspace *workspace,
	enum sweets_layout_kind from, enum sweets_layout_kind to) {
	if (workspace == NULL) {
		return;
	}
	sweets_layout_cover_finish(workspace);
	clear_workspace(workspace);
	workspace->layout_morph_reverse_pending = false;
	workspace->layout_cover_sync_pending = false;
	if (sweets_layout_cover_prepare(workspace, from, to)) {
		return;
	}
	if (from == SWEETS_LAYOUT_MONOCLE && to == SWEETS_LAYOUT_TILE) {
		workspace->layout_morph_reverse_pending = true;
		return;
	}
	if (from != SWEETS_LAYOUT_TILE || to != SWEETS_LAYOUT_MONOCLE ||
		workspace->output == NULL) {
		return;
	}

	struct sweets_compositor *compositor = workspace->output->compositor;
	const struct sweets_config *config = compositor->config;
	if (!config->anim_enabled || !config->anim_window_move_enabled ||
		config->anim_window_move_ms <= 0 ||
		!sweets_workspace_is_visible(workspace)) {
		return;
	}

	struct sweets_view *winner = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (morph_candidate(compositor, view) &&
			!sweets_layout_view_target_occluded(view)) {
			winner = view;
			break;
		}
	}
	if (winner == NULL) {
		return;
	}

	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		workspace->master_position, &horizontal, &master_low);
	(void)master_low;
	struct wlr_box winner_box = visual_box(winner);
	wl_list_for_each (view, &workspace->views, link) {
		if (view == winner || !morph_candidate(compositor, view) ||
			!sweets_layout_view_target_occluded(view) ||
			!shares_primary_slot(
				visual_box(view), winner_box, horizontal)) {
			continue;
		}
		view->move_anim.partition_fill = true;
		view->move_anim.partition_horizontal = horizontal;
		view->move_anim.partition_reverse = false;
		view->move_anim.partition_underlay = false;
	}
}

static struct wlr_box target_box(struct sweets_view *view) {
	if (view->txn.next_dirty) {
		return (struct wlr_box){
			.x = view->txn.next_x,
			.y = view->txn.next_y,
			.width = view->txn.next_w,
			.height = view->txn.next_h,
		};
	}
	return (struct wlr_box){
		.x = view->pending_x,
		.y = view->pending_y,
		.width = view->pending_w,
		.height = view->pending_h,
	};
}

static bool reverse_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->revealed && view->scene_tree != NULL &&
	       !view->close_requested &&
	       !sweets_arrange_view_skips_tiling(compositor, view) &&
	       !sweets_layout_view_target_occluded(view);
}

void sweets_layout_morph_prepare_staged(struct sweets_workspace *workspace) {
	if (workspace == NULL || !workspace->layout_morph_reverse_pending) {
		return;
	}
	workspace->layout_morph_reverse_pending = false;
	if (workspace->output == NULL) {
		return;
	}
	if (sweets_layout_cover_prepare_staged(workspace)) {
		return;
	}

	struct sweets_compositor *compositor = workspace->output->compositor;
	const struct sweets_config *config = compositor->config;
	if (!config->anim_enabled || !config->anim_window_move_enabled ||
		config->anim_window_move_ms <= 0 ||
		!sweets_workspace_is_visible(workspace)) {
		return;
	}

	struct sweets_view *winner = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!reverse_candidate(compositor, view) ||
			!view->scene_tree->node.enabled) {
			continue;
		}
		if (winner == NULL || view->focus_stamp > winner->focus_stamp) {
			winner = view;
		}
	}
	if (winner == NULL) {
		return;
	}

	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		workspace->master_position, &horizontal, &master_low);
	(void)master_low;
	struct wlr_box winner_box = target_box(winner);
	wl_list_for_each (view, &workspace->views, link) {
		if (view == winner || !reverse_candidate(compositor, view)) {
			continue;
		}
		if (!shares_primary_slot(
			    target_box(view), winner_box, horizontal)) {
			view->move_anim.partition_fill = false;
			view->move_anim.partition_horizontal = horizontal;
			view->move_anim.partition_reverse = false;
			view->move_anim.partition_underlay = true;
			continue;
		}
		view->move_anim.partition_fill = true;
		view->move_anim.partition_horizontal = horizontal;
		view->move_anim.partition_reverse = true;
		view->move_anim.partition_underlay = false;
	}
}

static void underlay_box(struct sweets_view *view, struct sweets_view *winner,
	struct wlr_box *box) {
	*box = (struct wlr_box){
		.x = view->move_anim.to_x,
		.y = view->move_anim.to_y,
		.width = view->move_anim.to_w,
		.height = view->move_anim.to_h,
	};
	if (view->move_anim.partition_horizontal) {
		bool low = view->move_anim.to_x < winner->move_anim.to_x;
		if (low) {
			box->width += winner->move_anim.cur_x -
				      winner->move_anim.to_x;
			return;
		}
		int delta = winner->move_anim.cur_x + winner->move_anim.cur_w -
			    winner->move_anim.to_x - winner->move_anim.to_w;
		box->x += delta;
		box->width -= delta;
		return;
	}

	bool low = view->move_anim.to_y < winner->move_anim.to_y;
	if (low) {
		box->height += winner->move_anim.cur_y - winner->move_anim.to_y;
		return;
	}
	int delta = winner->move_anim.cur_y + winner->move_anim.cur_h -
		    winner->move_anim.to_y - winner->move_anim.to_h;
	box->y += delta;
	box->height -= delta;
}

bool sweets_layout_morph_fill_box(
	struct sweets_view *view, struct wlr_box *box) {
	if (view == NULL || box == NULL ||
		(!view->move_anim.partition_fill &&
			!view->move_anim.partition_underlay) ||
		view->workspace == NULL) {
		return false;
	}

	struct sweets_view *winner;
	wl_list_for_each (winner, &view->workspace->views, link) {
		if (winner == view || !winner->move_anim.active ||
			winner->move_anim.target_occluded ||
			winner->move_anim.partition_fill ||
			winner->move_anim.partition_underlay ||
			winner->floating ||
			winner->mode != SWEETS_VIEW_NORMAL) {
			continue;
		}
		if (view->move_anim.partition_underlay) {
			underlay_box(view, winner, box);
			return true;
		}
		*box = view->move_anim.partition_reverse
			       ? (struct wlr_box){
					 .x = view->move_anim.to_x,
					 .y = view->move_anim.to_y,
					 .width = view->move_anim.to_w,
					 .height = view->move_anim.to_h,
				 }
			       : (struct wlr_box){
					 .x = view->move_anim.from_x,
					 .y = view->move_anim.from_y,
					 .width = view->move_anim.from_w,
					 .height = view->move_anim.from_h,
				 };
		if (view->move_anim.partition_horizontal) {
			box->x = winner->move_anim.cur_x;
			box->width = winner->move_anim.cur_w;
		} else {
			box->y = winner->move_anim.cur_y;
			box->height = winner->move_anim.cur_h;
		}
		return true;
	}
	return false;
}
