#include "anim/layout/cover_snapshot.h"

#include <stdbool.h>
#include <stdlib.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout/cover_geometry.h"
#include "anim/reveal_geometry.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct sweets_cover_snapshot {
	struct wlr_scene_tree *regions[SWEETS_LAYOUT_COVER_MAX_REGIONS];
	struct sweets_workspace *workspace;
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS];
	size_t survivor_count;
	size_t region_capacity;
	struct wlr_box bounds;
	sweets_cover_snapshot_member_fn member;
	const void *member_data;
};

static size_t snapshot_survivor_count(
	const struct sweets_cover_snapshot *snapshot) {
	return snapshot->survivor_count < SWEETS_LAYOUT_COVER_SURVIVORS
		       ? snapshot->survivor_count
		       : SWEETS_LAYOUT_COVER_SURVIVORS;
}

static size_t snapshot_region_count(
	const struct sweets_cover_snapshot *snapshot) {
	return snapshot->region_capacity < SWEETS_LAYOUT_COVER_MAX_REGIONS
		       ? snapshot->region_capacity
		       : SWEETS_LAYOUT_COVER_MAX_REGIONS;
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

static void raise_survivors(struct sweets_cover_snapshot *snapshot) {
	size_t count = snapshot_survivor_count(snapshot);
	if (count == 0) {
		return;
	}
	struct sweets_view *ordered[SWEETS_LAYOUT_COVER_SURVIVORS] = {
		snapshot->survivors[0], snapshot->survivors[1]};
	if (count == 2 && ordered[0]->focus_stamp > ordered[1]->focus_stamp) {
		struct sweets_view *tmp = ordered[0];
		ordered[0] = ordered[1];
		ordered[1] = tmp;
	}
	wlr_scene_node_raise_to_top(&ordered[0]->scene_tree->node);
	if (count == 2) {
		wlr_scene_node_raise_to_top(&ordered[1]->scene_tree->node);
	}
}

static void destroy_regions(struct sweets_cover_snapshot *snapshot) {
	for (size_t i = 0; i < SWEETS_LAYOUT_COVER_MAX_REGIONS; i++) {
		if (snapshot->regions[i] != NULL) {
			wlr_scene_node_destroy(&snapshot->regions[i]->node);
			snapshot->regions[i] = NULL;
		}
	}
}

static void set_matching_members_enabled(struct sweets_workspace *workspace,
	sweets_cover_snapshot_member_fn member, const void *member_data,
	bool enabled) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!member(view, member_data) || view->scene_tree == NULL) {
			continue;
		}
		bool show = enabled && view->revealed && !view->minimized &&
			    !view->close_requested;
		wlr_scene_node_set_enabled(&view->scene_tree->node, show);
	}
}

static void set_members_enabled(
	struct sweets_cover_snapshot *snapshot, bool enabled) {
	set_matching_members_enabled(snapshot->workspace, snapshot->member,
		snapshot->member_data, enabled);
}

static bool capture_regions(
	struct sweets_cover_snapshot *snapshot, struct wlr_scene_tree *parent) {
	size_t survivor_count = snapshot_survivor_count(snapshot);
	size_t region_count = snapshot_region_count(snapshot);
	set_members_enabled(snapshot, true);
	bool survivor_enabled[SWEETS_LAYOUT_COVER_SURVIVORS] = {0};
	for (size_t i = 0; i < survivor_count; i++) {
		survivor_enabled[i] =
			snapshot->survivors[i]->scene_tree->node.enabled;
		wlr_scene_node_set_enabled(
			&snapshot->survivors[i]->scene_tree->node, false);
	}
	snapshot->regions[0] = sweets_scene_snapshot(&parent->node, parent);
	for (size_t i = 0; i < survivor_count; i++) {
		wlr_scene_node_set_enabled(
			&snapshot->survivors[i]->scene_tree->node,
			survivor_enabled[i]);
	}
	if (snapshot->regions[0] != NULL) {
		for (size_t i = 1; i < region_count; i++) {
			snapshot->regions[i] = sweets_scene_snapshot(
				&snapshot->regions[0]->node, parent);
			if (snapshot->regions[i] == NULL) {
				break;
			}
		}
	}
	for (size_t i = 0; i < region_count; i++) {
		if (snapshot->regions[i] == NULL) {
			destroy_regions(snapshot);
			set_members_enabled(snapshot, true);
			return false;
		}
	}
	return true;
}

struct sweets_cover_snapshot *sweets_cover_snapshot_capture(
	struct sweets_workspace *workspace,
	struct sweets_view *const survivors[], size_t survivor_count,
	sweets_cover_snapshot_member_fn member, const void *member_data) {
	struct wlr_scene_tree *parent =
		workspace != NULL ? normal_tree(workspace) : NULL;
	if (workspace == NULL || workspace->output == NULL || parent == NULL ||
		member == NULL || survivor_count == 0 ||
		survivor_count > SWEETS_LAYOUT_COVER_SURVIVORS) {
		if (workspace != NULL && member != NULL) {
			set_matching_members_enabled(
				workspace, member, member_data, true);
		}
		return NULL;
	}
	for (size_t i = 0; i < survivor_count; i++) {
		if (survivors[i] == NULL || survivors[i]->scene_tree == NULL) {
			set_matching_members_enabled(
				workspace, member, member_data, true);
			return NULL;
		}
	}

	struct sweets_cover_snapshot *snapshot = calloc(1, sizeof(*snapshot));
	if (snapshot == NULL) {
		set_matching_members_enabled(
			workspace, member, member_data, true);
		return NULL;
	}
	snapshot->workspace = workspace;
	snapshot->survivor_count = survivor_count;
	snapshot->region_capacity = survivor_count == 1
					    ? SWEETS_LAYOUT_COVER_REGIONS
					    : SWEETS_LAYOUT_COVER_MAX_REGIONS;
	snapshot->bounds = workspace->output->usable_area;
	snapshot->member = member;
	snapshot->member_data = member_data;
	for (size_t i = 0; i < survivor_count; i++) {
		snapshot->survivors[i] = survivors[i];
	}
	if (!capture_regions(snapshot, parent)) {
		free(snapshot);
		return NULL;
	}

	set_members_enabled(snapshot, false);
	raise_survivors(snapshot);
	sweets_cover_snapshot_update(snapshot);
	return snapshot;
}

void sweets_cover_snapshot_update(struct sweets_cover_snapshot *snapshot) {
	if (snapshot == NULL) {
		return;
	}
	size_t survivor_count = snapshot_survivor_count(snapshot);
	size_t region_count = snapshot_region_count(snapshot);
	struct wlr_box blockers[SWEETS_LAYOUT_COVER_SURVIVORS] = {0};
	for (size_t i = 0; i < survivor_count; i++) {
		blockers[i] = sweets_reveal_blocker_with_gap(
			survivor_box(snapshot->survivors[i]),
			snapshot->workspace->output->compositor->config
				->gap_inner);
	}
	struct wlr_box regions[SWEETS_LAYOUT_COVER_MAX_REGIONS];
	sweets_layout_cover_regions_around(
		snapshot->bounds, blockers, survivor_count, regions);
	for (size_t i = 0; i < region_count; i++) {
		sweets_scene_snapshot_set_clip(
			snapshot->regions[i], &regions[i]);
	}
}

void sweets_cover_snapshot_restore_members(
	struct sweets_cover_snapshot *snapshot) {
	if (snapshot != NULL) {
		set_members_enabled(snapshot, true);
	}
}

void sweets_cover_snapshot_destroy(struct sweets_cover_snapshot *snapshot) {
	if (snapshot == NULL) {
		return;
	}
	destroy_regions(snapshot);
	free(snapshot);
}
