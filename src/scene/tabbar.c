#include "scene/tabbar.h"

#include <stdlib.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/geometry/tabbed.h"
#include "layout/group/group.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/tab_strip.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

// Every tab strip is a group strip now (monocle is a whole-workspace group);
// all strips draw into one workspace-owned tree, raised above window content

static void clear_children(struct wlr_scene_tree *tree) {
	struct wlr_scene_node *node, *tmp;
	wl_list_for_each_safe (node, tmp, &tree->children, link) {
		wlr_scene_node_destroy(node);
	}
}

static void hide(struct sweets_workspace *workspace) {
	if (workspace->group_bars_tree != NULL) {
		clear_children(workspace->group_bars_tree);
		wlr_scene_node_set_enabled(
			&workspace->group_bars_tree->node, false);
	}
}

void sweets_tabbar_hide(struct sweets_workspace *workspace) {
	if (workspace != NULL) {
		hide(workspace);
	}
}

void sweets_tabbar_destroy(struct sweets_workspace *workspace) {
	if (workspace->group_bars_tree != NULL) {
		wlr_scene_node_destroy(&workspace->group_bars_tree->node);
		workspace->group_bars_tree = NULL;
	}
}

// Fill `out` with a group's members in tab order; returns the count written
static int collect(
	struct sweets_group *group, struct sweets_view **out, int cap) {
	int n = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &group->workspace->views, link) {
		if (view->group == group && n < cap) {
			out[n++] = view;
		}
	}
	return n;
}

static bool workspace_has_group(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->group != NULL) {
			return true;
		}
	}
	return false;
}

static bool group_bar_box(struct sweets_workspace *workspace,
	struct sweets_group *group, struct wlr_box *out) {
	const struct sweets_config *config =
		workspace->output->compositor->config;
	return sweets_tabbed_bar_box(
		group->slot, 0, config->gap_inner, config->tabbar_height, out);
}

static void draw_group(struct sweets_workspace *workspace,
	struct sweets_group *group, double scale) {
	struct wlr_box bar;
	if (!group_bar_box(workspace, group, &bar) ||
		group->member_count == 0) {
		return;
	}
	struct sweets_view **members = (struct sweets_view **)calloc(
		group->member_count, sizeof(*members));
	if (members == NULL) {
		return;
	}
	int count = collect(group, members, (int)group->member_count);
	struct wlr_scene_tree *bar_tree =
		wlr_scene_tree_create(workspace->group_bars_tree);
	if (bar_tree != NULL) {
		wlr_scene_node_set_position(&bar_tree->node, bar.x, bar.y);
		const struct sweets_config *config =
			workspace->output->compositor->config;
		sweets_tab_strip_draw(bar_tree, bar, members, count,
			sweets_group_active(group), config, scale);
	}
	free((void *)members);
}

void sweets_tabbar_update(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->output == NULL) {
		return;
	}
	// Wait until geometry lands so a strip never paints on a stale slot;
	// txn apply re-runs this once the relayout settles
	if (sweets_layout_relayout_inflight(workspace)) {
		return;
	}
	if (!sweets_workspace_is_visible(workspace) ||
		!workspace_has_group(workspace)) {
		hide(workspace);
		return;
	}
	if (workspace->group_bars_tree == NULL) {
		workspace->group_bars_tree = wlr_scene_tree_create(
			sweets_workspace_normal_tree(workspace));
		if (workspace->group_bars_tree == NULL) {
			return;
		}
	}
	clear_children(workspace->group_bars_tree);

	double scale = workspace->output->wlr_output->scale;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		struct sweets_group *group = view->group;
		// Draw each group once, at its first member
		if (group != NULL && view == sweets_group_first(group)) {
			draw_group(workspace, group, scale);
		}
	}
	// Strips sit above the tiled window content
	wlr_scene_node_raise_to_top(&workspace->group_bars_tree->node);
	wlr_scene_node_set_enabled(&workspace->group_bars_tree->node, true);
}

struct sweets_view *sweets_tabbar_view_at(
	struct sweets_workspace *workspace, double lx, double ly) {
	if (workspace == NULL || workspace->output == NULL ||
		!sweets_workspace_is_visible(workspace)) {
		return NULL;
	}
	const struct sweets_config *config =
		workspace->output->compositor->config;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		struct sweets_group *group = view->group;
		if (group == NULL || view != sweets_group_first(group)) {
			continue;
		}
		struct wlr_box bar;
		if (!group_bar_box(workspace, group, &bar) ||
			group->member_count == 0) {
			continue;
		}
		if (lx < bar.x || lx >= bar.x + bar.width || ly < bar.y ||
			ly >= bar.y + bar.height) {
			continue;
		}
		struct sweets_view **members = (struct sweets_view **)calloc(
			group->member_count, sizeof(*members));
		if (members == NULL) {
			return NULL;
		}
		int count = collect(group, members, (int)group->member_count);
		int index = sweets_tabbed_segment_index(
			bar, count, config->tabbar_gap, lx);
		struct sweets_view *hit =
			index >= 0 && index < count ? members[index] : NULL;
		free((void *)members);
		return hit;
	}
	return NULL;
}
