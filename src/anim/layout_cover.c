#include "anim/layout_cover.h"

#include <stdlib.h>
#include <wlr/types/wlr_scene.h>

#include "anim/reveal_geometry.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct sweets_layout_cover {
	struct wlr_scene_tree *regions[SWEETS_LAYOUT_COVER_REGIONS];
	struct sweets_view *winner;
	struct wlr_box bounds;
	enum sweets_layout_kind layout;
	bool reverse;
	bool captured;
};

static struct wlr_scene_tree *normal_tree(struct sweets_workspace *workspace) {
	if (workspace->normal_tree != NULL) {
		return workspace->normal_tree;
	}
	return workspace->output != NULL
		       ? workspace->output->compositor->normal_tree
		       : NULL;
}

static struct wlr_box winner_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	return (struct wlr_box){
		.x = view->move_anim_active ? view->move_cur_x
					    : view->scene_tree->node.x,
		.y = view->move_anim_active ? view->move_cur_y
					    : view->scene_tree->node.y,
		.width = (view->move_anim_active ? view->move_cur_w
						 : view->tile_w) +
			 2 * border,
		.height = (view->move_anim_active ? view->move_cur_h
						  : view->tile_h) +
			  2 * border,
	};
}

void sweets_layout_cover_regions(struct wlr_box bounds, struct wlr_box blocker,
	struct wlr_box regions[SWEETS_LAYOUT_COVER_REGIONS]) {
	for (int i = 0; i < SWEETS_LAYOUT_COVER_REGIONS; i++) {
		regions[i] = (struct wlr_box){0};
	}
	struct wlr_box cut;
	if (!wlr_box_intersection(&cut, &bounds, &blocker)) {
		regions[0] = bounds;
		return;
	}
	regions[0] = (struct wlr_box){
		bounds.x, bounds.y, bounds.width, cut.y - bounds.y};
	regions[1] = (struct wlr_box){bounds.x, cut.y + cut.height,
		bounds.width, bounds.y + bounds.height - cut.y - cut.height};
	regions[2] =
		(struct wlr_box){bounds.x, cut.y, cut.x - bounds.x, cut.height};
	regions[3] = (struct wlr_box){cut.x + cut.width, cut.y,
		bounds.x + bounds.width - cut.x - cut.width, cut.height};
}

static void destroy_regions(struct sweets_layout_cover *cover) {
	for (int i = 0; i < SWEETS_LAYOUT_COVER_REGIONS; i++) {
		if (cover->regions[i] != NULL) {
			wlr_scene_node_destroy(&cover->regions[i]->node);
			cover->regions[i] = NULL;
		}
	}
	cover->captured = false;
}

static void set_members_enabled(
	struct sweets_workspace *workspace, bool enabled) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->move_anim_stationary_underlay ||
			view->scene_tree == NULL) {
			continue;
		}
		bool show = enabled && view->revealed && !view->minimized &&
			    !view->close_requested;
		wlr_scene_node_set_enabled(&view->scene_tree->node, show);
	}
}

static bool capture_regions(struct sweets_workspace *workspace) {
	struct sweets_layout_cover *cover = workspace->layout_cover;
	struct wlr_scene_tree *parent = normal_tree(workspace);
	if (cover == NULL || parent == NULL || cover->winner == NULL ||
		cover->winner->scene_tree == NULL) {
		return false;
	}
	destroy_regions(cover);
	set_members_enabled(workspace, true);
	bool winner_enabled = cover->winner->scene_tree->node.enabled;
	wlr_scene_node_set_enabled(&cover->winner->scene_tree->node, false);
	cover->regions[0] = sweets_scene_snapshot(&parent->node, parent);
	wlr_scene_node_set_enabled(
		&cover->winner->scene_tree->node, winner_enabled);
	if (cover->regions[0] != NULL) {
		for (int i = 1; i < SWEETS_LAYOUT_COVER_REGIONS; i++) {
			cover->regions[i] = sweets_scene_snapshot(
				&cover->regions[0]->node, parent);
			if (cover->regions[i] == NULL) {
				break;
			}
		}
	}
	for (int i = 0; i < SWEETS_LAYOUT_COVER_REGIONS; i++) {
		if (cover->regions[i] == NULL) {
			destroy_regions(cover);
			set_members_enabled(workspace, true);
			return false;
		}
	}
	cover->captured = true;
	set_members_enabled(workspace, false);
	wlr_scene_node_raise_to_top(&cover->winner->scene_tree->node);
	sweets_layout_cover_update(workspace, cover->winner);
	return true;
}

static bool create_cover(struct sweets_workspace *workspace,
	struct sweets_view *winner, enum sweets_layout_kind layout,
	bool reverse) {
	sweets_layout_cover_finish(workspace);
	struct sweets_layout_cover *cover = calloc(1, sizeof(*cover));
	if (cover == NULL) {
		return false;
	}
	cover->winner = winner;
	cover->bounds = workspace->output->usable_area;
	cover->layout = layout;
	cover->reverse = reverse;
	workspace->layout_cover = cover;
	return true;
}

static bool cover_enabled(struct sweets_workspace *workspace) {
	if (workspace->output == NULL) {
		return false;
	}
	const struct sweets_config *config =
		workspace->output->compositor->config;
	return config->anim_enabled && config->anim_window_move_enabled &&
	       config->anim_window_move_ms > 0 &&
	       sweets_workspace_is_visible(workspace);
}

static bool entering_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->revealed && view->scene_tree != NULL &&
	       view->scene_tree->node.enabled && !view->close_requested &&
	       !sweets_arrange_view_skips_tiling(compositor, view);
}

static bool leaving_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->revealed && view->scene_tree != NULL &&
	       !view->close_requested &&
	       !sweets_arrange_view_skips_tiling(compositor, view) &&
	       !sweets_layout_view_target_occluded(view);
}

static struct sweets_view *entering_winner(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (entering_candidate(compositor, view) &&
			!sweets_layout_view_target_occluded(view)) {
			return view;
		}
	}
	return NULL;
}

static struct sweets_view *leaving_winner(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct sweets_view *winner = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!leaving_candidate(compositor, view) ||
			!view->scene_tree->node.enabled) {
			continue;
		}
		if (winner == NULL || view->focus_stamp > winner->focus_stamp) {
			winner = view;
		}
	}
	return winner;
}

static bool bidirectional_cover_layout(enum sweets_layout_kind layout) {
	return layout == SWEETS_LAYOUT_GRID ||
	       layout == SWEETS_LAYOUT_CENTERED_MASTER ||
	       layout == SWEETS_LAYOUT_DWINDLE;
}

static bool entry_cover_layout(enum sweets_layout_kind layout) {
	return bidirectional_cover_layout(layout) ||
	       layout == SWEETS_LAYOUT_DECK;
}

static bool master_layout(enum sweets_layout_kind layout) {
	return layout == SWEETS_LAYOUT_CENTERED_MASTER ||
	       layout == SWEETS_LAYOUT_DWINDLE;
}

static bool non_master_winner(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, struct sweets_view *winner) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		return winner != view &&
		       (view->group == NULL || winner->group != view->group);
	}
	return false;
}

bool sweets_layout_cover_prepare(struct sweets_workspace *workspace,
	enum sweets_layout_kind from, enum sweets_layout_kind to) {
	bool entering = entry_cover_layout(from) && to == SWEETS_LAYOUT_MONOCLE;
	bool leaving =
		from == SWEETS_LAYOUT_MONOCLE && bidirectional_cover_layout(to);
	if (workspace == NULL || (!entering && !leaving)) {
		return false;
	}
	enum sweets_layout_kind layout = entering ? from : to;
	struct sweets_compositor *compositor =
		workspace->output != NULL ? workspace->output->compositor
					  : NULL;
	struct sweets_view *winner = NULL;
	if (master_layout(layout)) {
		if (compositor == NULL) {
			return false;
		}
		winner = entering ? entering_winner(compositor, workspace)
				  : leaving_winner(compositor, workspace);
		if (winner == NULL ||
			!non_master_winner(compositor, workspace, winner)) {
			return false;
		}
	}
	if (leaving) {
		workspace->layout_morph_reverse_pending = true;
		return true;
	}
	if (!cover_enabled(workspace)) {
		return true;
	}

	winner = winner != NULL ? winner
				: entering_winner(compositor, workspace);
	if (winner == NULL) {
		return true;
	}
	wlr_scene_node_raise_to_top(&winner->scene_tree->node);

	bool held = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view != winner && entering_candidate(compositor, view) &&
			sweets_layout_view_target_occluded(view)) {
			view->move_anim_stationary_underlay = true;
			held = true;
		}
	}
	workspace->layout_cover_sync_pending = held;
	if (held && create_cover(workspace, winner, layout, false) &&
		!capture_regions(workspace)) {
		sweets_layout_cover_finish(workspace);
	}
	return true;
}

bool sweets_layout_cover_holds_geometry(const struct sweets_view *view) {
	return view != NULL && view->workspace != NULL &&
	       view->workspace->layout_cover_sync_pending &&
	       view->workspace->layout == SWEETS_LAYOUT_MONOCLE &&
	       view->move_anim_stationary_underlay;
}

bool sweets_layout_cover_take_hidden_sync(struct sweets_workspace *workspace) {
	if (workspace == NULL || !workspace->layout_cover_sync_pending) {
		return false;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->move_anim_active) {
			return false;
		}
	}
	workspace->layout_cover_sync_pending = false;
	wl_list_for_each (view, &workspace->views, link) {
		view->move_anim_stationary_underlay = false;
	}
	return true;
}

bool sweets_layout_cover_prepare_staged(struct sweets_workspace *workspace) {
	if (workspace == NULL ||
		!bidirectional_cover_layout(workspace->layout)) {
		return false;
	}
	if (!cover_enabled(workspace)) {
		return true;
	}

	struct sweets_compositor *compositor = workspace->output->compositor;
	struct sweets_view *winner = leaving_winner(compositor, workspace);
	if (winner == NULL) {
		return true;
	}
	if (master_layout(workspace->layout) &&
		!non_master_winner(compositor, workspace, winner)) {
		return false;
	}
	wlr_scene_node_raise_to_top(&winner->scene_tree->node);

	struct sweets_view *view;
	bool held = false;
	wl_list_for_each (view, &workspace->views, link) {
		if (view == winner || !leaving_candidate(compositor, view)) {
			continue;
		}
		view->move_anim_partition_fill = false;
		view->move_anim_partition_reverse = false;
		view->move_anim_partition_underlay = true;
		view->move_anim_stationary_underlay = true;
		held = true;
	}
	if (held) {
		create_cover(workspace, winner, workspace->layout, true);
	}
	return true;
}

void sweets_layout_cover_capture_staged(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->layout_cover == NULL ||
		!workspace->layout_cover->reverse) {
		return;
	}
	if (!capture_regions(workspace)) {
		sweets_layout_cover_finish(workspace);
	}
}

void sweets_layout_cover_update(
	struct sweets_workspace *workspace, struct sweets_view *winner) {
	if (workspace == NULL || workspace->layout_cover == NULL) {
		return;
	}
	struct sweets_layout_cover *cover = workspace->layout_cover;
	if (!cover->captured || cover->winner != winner) {
		return;
	}
	struct wlr_box blocker =
		sweets_reveal_blocker_with_gap(winner_box(winner),
			workspace->output->compositor->config->gap_inner);
	struct wlr_box regions[SWEETS_LAYOUT_COVER_REGIONS];
	sweets_layout_cover_regions(cover->bounds, blocker, regions);
	for (int i = 0; i < SWEETS_LAYOUT_COVER_REGIONS; i++) {
		sweets_scene_snapshot_set_clip(cover->regions[i], &regions[i]);
	}
}

bool sweets_layout_cover_owns_view(const struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->workspace->layout_cover == NULL) {
		return false;
	}
	struct sweets_layout_cover *cover = view->workspace->layout_cover;
	return cover->captured && cover->winner != view &&
	       view->move_anim_stationary_underlay;
}

void sweets_layout_cover_finish(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->layout_cover == NULL) {
		return;
	}
	struct sweets_layout_cover *cover = workspace->layout_cover;
	workspace->layout_cover = NULL;
	if (cover->reverse && workspace->layout == cover->layout &&
		cover->captured) {
		set_members_enabled(workspace, true);
	}
	destroy_regions(cover);
	free(cover);
}
