#include "anim/layout_cover.h"

#include <stdlib.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout_cover_policy.h"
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
	struct wlr_scene_tree *regions[SWEETS_LAYOUT_COVER_MAX_REGIONS];
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS];
	size_t survivor_count;
	size_t region_capacity;
	struct wlr_box bounds;
	enum sweets_layout_kind layout;
	bool reverse;
	bool captured;
};

static size_t survivor_count(const struct sweets_layout_cover *cover) {
	return cover->survivor_count < SWEETS_LAYOUT_COVER_SURVIVORS
		       ? cover->survivor_count
		       : SWEETS_LAYOUT_COVER_SURVIVORS;
}

static struct wlr_scene_tree *normal_tree(struct sweets_workspace *workspace) {
	if (workspace->normal_tree != NULL) {
		return workspace->normal_tree;
	}
	return workspace->output != NULL
		       ? workspace->output->compositor->normal_tree
		       : NULL;
}

static struct wlr_box survivor_box(struct sweets_view *view) {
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

static bool is_survivor(const struct sweets_layout_cover *cover,
	const struct sweets_view *view) {
	for (size_t i = 0; i < survivor_count(cover); i++) {
		if (cover->survivors[i] == view) {
			return true;
		}
	}
	return false;
}

static void raise_survivors(struct sweets_layout_cover *cover) {
	struct sweets_view *ordered[SWEETS_LAYOUT_COVER_SURVIVORS] = {
		cover->survivors[0], cover->survivors[1]};
	if (cover->survivor_count == 2 &&
		ordered[0]->focus_stamp > ordered[1]->focus_stamp) {
		struct sweets_view *tmp = ordered[0];
		ordered[0] = ordered[1];
		ordered[1] = tmp;
	}
	for (size_t i = 0; i < survivor_count(cover); i++) {
		wlr_scene_node_raise_to_top(&ordered[i]->scene_tree->node);
	}
}

static void destroy_regions(struct sweets_layout_cover *cover) {
	for (size_t i = 0; i < SWEETS_LAYOUT_COVER_MAX_REGIONS; i++) {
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
	if (cover == NULL || parent == NULL || cover->survivor_count == 0) {
		return false;
	}
	for (size_t i = 0; i < survivor_count(cover); i++) {
		if (cover->survivors[i] == NULL ||
			cover->survivors[i]->scene_tree == NULL) {
			return false;
		}
	}
	destroy_regions(cover);
	set_members_enabled(workspace, true);
	bool survivor_enabled[SWEETS_LAYOUT_COVER_SURVIVORS] = {0};
	for (size_t i = 0; i < survivor_count(cover); i++) {
		survivor_enabled[i] =
			cover->survivors[i]->scene_tree->node.enabled;
		wlr_scene_node_set_enabled(
			&cover->survivors[i]->scene_tree->node, false);
	}
	cover->regions[0] = sweets_scene_snapshot(&parent->node, parent);
	for (size_t i = 0; i < survivor_count(cover); i++) {
		wlr_scene_node_set_enabled(
			&cover->survivors[i]->scene_tree->node,
			survivor_enabled[i]);
	}
	if (cover->regions[0] != NULL) {
		for (size_t i = 1; i < cover->region_capacity; i++) {
			cover->regions[i] = sweets_scene_snapshot(
				&cover->regions[0]->node, parent);
			if (cover->regions[i] == NULL) {
				break;
			}
		}
	}
	for (size_t i = 0; i < cover->region_capacity; i++) {
		if (cover->regions[i] == NULL) {
			destroy_regions(cover);
			set_members_enabled(workspace, true);
			return false;
		}
	}
	cover->captured = true;
	set_members_enabled(workspace, false);
	raise_survivors(cover);
	sweets_layout_cover_update(workspace, cover->survivors[0]);
	return true;
}

static bool create_cover(struct sweets_workspace *workspace,
	struct sweets_view *first, struct sweets_view *second,
	enum sweets_layout_kind layout, bool reverse) {
	sweets_layout_cover_finish(workspace);
	struct sweets_layout_cover *cover = calloc(1, sizeof(*cover));
	if (cover == NULL) {
		return false;
	}
	cover->survivors[0] = first;
	cover->survivor_count = 1;
	if (second != NULL) {
		cover->survivors[cover->survivor_count++] = second;
	}
	cover->region_capacity = cover->survivor_count == 1
					 ? SWEETS_LAYOUT_COVER_REGIONS
					 : SWEETS_LAYOUT_COVER_MAX_REGIONS;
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

static bool bidirectional_cover_layout(enum sweets_layout_kind layout) {
	return layout == SWEETS_LAYOUT_GRID ||
	       layout == SWEETS_LAYOUT_CENTERED_MASTER ||
	       layout == SWEETS_LAYOUT_DWINDLE;
}

static bool entry_cover_layout(enum sweets_layout_kind layout) {
	return bidirectional_cover_layout(layout) ||
	       layout == SWEETS_LAYOUT_DECK;
}

static bool reverse_cover_layout(enum sweets_layout_kind layout) {
	return bidirectional_cover_layout(layout) ||
	       layout == SWEETS_LAYOUT_TILE;
}

static bool master_layout(enum sweets_layout_kind layout) {
	return layout == SWEETS_LAYOUT_CENTERED_MASTER ||
	       layout == SWEETS_LAYOUT_DWINDLE;
}

bool sweets_layout_cover_prepare(struct sweets_workspace *workspace,
	enum sweets_layout_kind from, enum sweets_layout_kind to) {
	bool entering = entry_cover_layout(from) && to == SWEETS_LAYOUT_MONOCLE;
	bool leaving =
		from == SWEETS_LAYOUT_MONOCLE && reverse_cover_layout(to);
	bool partitioned_to_deck =
		to == SWEETS_LAYOUT_DECK &&
		(from == SWEETS_LAYOUT_GRID || from == SWEETS_LAYOUT_DWINDLE);
	bool deck_to_partitioned =
		from == SWEETS_LAYOUT_DECK &&
		(to == SWEETS_LAYOUT_GRID || to == SWEETS_LAYOUT_DWINDLE);
	leaving = leaving || deck_to_partitioned;
	if (workspace == NULL ||
		(!entering && !leaving && !partitioned_to_deck)) {
		return false;
	}
	enum sweets_layout_kind layout = entering ? from : to;
	struct sweets_compositor *compositor =
		workspace->output != NULL ? workspace->output->compositor
					  : NULL;
	struct sweets_view *winner = NULL;
	if (master_layout(layout) && !deck_to_partitioned) {
		if (compositor == NULL) {
			return false;
		}
		winner = entering ? sweets_layout_cover_entering_winner(
					    compositor, workspace)
				  : sweets_layout_cover_leaving_winner(
					    compositor, workspace);
		if (winner == NULL || !sweets_layout_cover_non_master_winner(
					      compositor, workspace, winner)) {
			return false;
		}
	}
	if (leaving) {
		workspace->layout_morph_reverse_pending = true;
		if (deck_to_partitioned && cover_enabled(workspace)) {
			struct sweets_view
				*survivors[SWEETS_LAYOUT_COVER_SURVIVORS] = {0};
			if (sweets_layout_cover_visible_survivors(
				    compositor, workspace, survivors) ==
				SWEETS_LAYOUT_COVER_SURVIVORS) {
				create_cover(workspace, survivors[0],
					survivors[1], to, true);
			}
		}
		return true;
	}
	if (!cover_enabled(workspace)) {
		return true;
	}
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS] = {0};
	if (partitioned_to_deck &&
		sweets_layout_cover_target_survivors(compositor, workspace,
			survivors) != SWEETS_LAYOUT_COVER_SURVIVORS) {
		return false;
	}

	winner = winner != NULL	       ? winner
		 : partitioned_to_deck ? survivors[0]
				       : sweets_layout_cover_entering_winner(
						 compositor, workspace);
	if (winner == NULL) {
		return true;
	}
	if (!partitioned_to_deck) {
		wlr_scene_node_raise_to_top(&winner->scene_tree->node);
	}

	bool held = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		bool live = view == winner ||
			    (partitioned_to_deck && view == survivors[1]);
		if (!live &&
			sweets_layout_cover_entry_candidate(compositor, view) &&
			sweets_layout_view_target_occluded(view)) {
			view->move_anim_stationary_underlay = true;
			held = true;
		}
	}
	workspace->layout_cover_sync_pending = held;
	if (held &&
		create_cover(workspace, winner, survivors[1], layout, false) &&
		!capture_regions(workspace)) {
		sweets_layout_cover_finish(workspace);
	}
	return true;
}

static bool stage_reverse_underlays(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace,
	const struct sweets_layout_cover *cover, struct sweets_view *winner) {
	bool held = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		bool live = cover != NULL ? is_survivor(cover, view)
					  : view == winner;
		if (live || !sweets_layout_cover_leaving_candidate(
				    compositor, view)) {
			continue;
		}
		view->move_anim_partition_fill = false;
		view->move_anim_partition_horizontal = false;
		view->move_anim_partition_reverse = false;
		view->move_anim_partition_underlay = true;
		view->move_anim_stationary_underlay = true;
		held = true;
	}
	return held;
}

bool sweets_layout_cover_holds_geometry(const struct sweets_view *view) {
	return view != NULL && view->workspace != NULL &&
	       view->workspace->layout_cover_sync_pending &&
	       (view->workspace->layout == SWEETS_LAYOUT_MONOCLE ||
		       view->workspace->layout == SWEETS_LAYOUT_DECK) &&
	       view->move_anim_stationary_underlay;
}

bool sweets_layout_cover_take_hidden_sync(struct sweets_workspace *workspace) {
	if (workspace == NULL || !workspace->layout_cover_sync_pending) {
		return false;
	}
	struct sweets_layout_cover *cover = workspace->layout_cover;
	if (cover != NULL) {
		for (size_t i = 0; i < survivor_count(cover); i++) {
			struct sweets_view *view = cover->survivors[i];
			if (view->txn_member || view->pending_dirty ||
				view->txn_late_reveal) {
				return false;
			}
		}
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
	if (workspace == NULL || !reverse_cover_layout(workspace->layout)) {
		return false;
	}
	if (!cover_enabled(workspace)) {
		return true;
	}

	struct sweets_compositor *compositor = workspace->output->compositor;
	struct sweets_layout_cover *cover = workspace->layout_cover;
	if (cover != NULL && cover->reverse && cover->survivor_count == 2) {
		if (!stage_reverse_underlays(
			    compositor, workspace, cover, NULL)) {
			sweets_layout_cover_finish(workspace);
		}
		return true;
	}
	struct sweets_view *winner =
		sweets_layout_cover_leaving_winner(compositor, workspace);
	if (winner == NULL) {
		return true;
	}
	if (master_layout(workspace->layout) &&
		!sweets_layout_cover_non_master_winner(
			compositor, workspace, winner)) {
		return false;
	}
	wlr_scene_node_raise_to_top(&winner->scene_tree->node);

	bool held =
		stage_reverse_underlays(compositor, workspace, NULL, winner);
	if (held) {
		create_cover(workspace, winner, NULL, workspace->layout, true);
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
		return;
	}
	sweets_layout_cover_maybe_finish(workspace);
}

void sweets_layout_cover_update(
	struct sweets_workspace *workspace, struct sweets_view *survivor) {
	if (workspace == NULL || workspace->layout_cover == NULL) {
		return;
	}
	struct sweets_layout_cover *cover = workspace->layout_cover;
	if (!cover->captured || !is_survivor(cover, survivor)) {
		return;
	}
	size_t count = survivor_count(cover);
	struct wlr_box blockers[SWEETS_LAYOUT_COVER_SURVIVORS] = {0};
	for (size_t i = 0; i < count; i++) {
		blockers[i] = sweets_reveal_blocker_with_gap(
			survivor_box(cover->survivors[i]),
			workspace->output->compositor->config->gap_inner);
	}
	struct wlr_box regions[SWEETS_LAYOUT_COVER_MAX_REGIONS];
	sweets_layout_cover_regions_around(
		cover->bounds, blockers, count, regions);
	for (size_t i = 0; i < cover->region_capacity; i++) {
		sweets_scene_snapshot_set_clip(cover->regions[i], &regions[i]);
	}
}

bool sweets_layout_cover_owns_view(const struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->workspace->layout_cover == NULL) {
		return false;
	}
	struct sweets_layout_cover *cover = view->workspace->layout_cover;
	return cover->captured && !is_survivor(cover, view) &&
	       view->move_anim_stationary_underlay;
}

void sweets_layout_cover_maybe_finish(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->layout_cover == NULL) {
		return;
	}
	struct sweets_layout_cover *cover = workspace->layout_cover;
	for (size_t i = 0; i < survivor_count(cover); i++) {
		struct sweets_view *view = cover->survivors[i];
		if (view->move_anim_active || view->txn_member ||
			view->pending_dirty || view->txn_late_reveal) {
			return;
		}
	}
	sweets_layout_cover_finish(workspace);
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
