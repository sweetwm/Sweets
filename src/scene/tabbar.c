#include "scene/tabbar.h"

#include <stdlib.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/gaps.h"
#include "layout/geometry/tabbed.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/group_tabbar.h"
#include "scene/tab_strip.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool tabbar_bar_box(const struct sweets_config *config,
	struct wlr_box area, struct wlr_box *out) {
	struct sweets_resolved_gaps gaps = sweets_gaps_resolve(config, 1);
	return sweets_tabbed_bar_box(
		area, gaps.outer, gaps.inner, config->tabbar_height, out);
}

static void clear_children(struct wlr_scene_tree *tree) {
	struct wlr_scene_node *node, *tmp;
	wl_list_for_each_safe (node, tmp, &tree->children, link) {
		wlr_scene_node_destroy(node);
	}
}

static void hide(struct sweets_workspace *workspace) {
	if (workspace->tabbar_tree != NULL) {
		clear_children(workspace->tabbar_tree);
		wlr_scene_node_set_enabled(
			&workspace->tabbar_tree->node, false);
	}
}

void sweets_tabbar_hide(struct sweets_workspace *workspace) {
	if (workspace != NULL) {
		hide(workspace);
		sweets_group_tabbar_hide(workspace);
	}
}

void sweets_tabbar_destroy(struct sweets_workspace *workspace) {
	if (workspace->tabbar_tree != NULL) {
		wlr_scene_node_destroy(&workspace->tabbar_tree->node);
		workspace->tabbar_tree = NULL;
	}
	sweets_group_tabbar_destroy(workspace);
}

// Which tab is drawn as active: the tiled view most recently focused
static struct sweets_view *active_tab(
	struct sweets_compositor *compositor, struct sweets_workspace *ws) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

static int count_tabs(
	struct sweets_compositor *compositor, struct sweets_workspace *ws) {
	int count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, view)) {
			count++;
		}
	}
	return count;
}

// Fill `out` with the workspace's tiled views in order; returns the count
static int collect_tiled(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, struct sweets_view **out, int cap) {
	int n = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, view) &&
			n < cap) {
			out[n++] = view;
		}
	}
	return n;
}

// The monocle whole-workspace strip: every tiled view is a tab
static void update_monocle(struct sweets_workspace *workspace) {
	if (!sweets_workspace_tabs_active(workspace) ||
		!sweets_workspace_is_visible(workspace)) {
		hide(workspace);
		return;
	}
	struct sweets_compositor *compositor = workspace->output->compositor;
	const struct sweets_config *config = compositor->config;
	int count = count_tabs(compositor, workspace);
	struct wlr_box bar;
	if (count == 0 ||
		!tabbar_bar_box(config, workspace->output->usable_area, &bar)) {
		hide(workspace);
		return;
	}

	struct sweets_view **tabs =
		(struct sweets_view **)calloc(count, sizeof(*tabs));
	if (tabs == NULL) {
		return;
	}
	if (workspace->tabbar_tree == NULL) {
		workspace->tabbar_tree = wlr_scene_tree_create(
			sweets_workspace_normal_tree(workspace));
	}
	if (workspace->tabbar_tree == NULL) {
		free((void *)tabs);
		return;
	}
	clear_children(workspace->tabbar_tree);
	wlr_scene_node_set_position(
		&workspace->tabbar_tree->node, bar.x, bar.y);

	int n = collect_tiled(compositor, workspace, tabs, count);
	sweets_tab_strip_draw(workspace->tabbar_tree, bar, tabs, n,
		active_tab(compositor, workspace), config,
		workspace->output->wlr_output->scale);
	free((void *)tabs);

	// Draw the strip above the tiled window content
	wlr_scene_node_raise_to_top(&workspace->tabbar_tree->node);
	wlr_scene_node_set_enabled(&workspace->tabbar_tree->node, true);
}

void sweets_tabbar_update(struct sweets_workspace *workspace) {
	if (workspace == NULL || workspace->output == NULL) {
		return;
	}
	// Both strips wait until geometry lands so they never paint on a stale
	// slot; txn apply re-runs this once the relayout settles
	if (sweets_layout_relayout_inflight(workspace)) {
		return;
	}
	update_monocle(workspace);
	sweets_group_tabbar_update(workspace);
}

static struct sweets_view *nth_tab(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, int n) {
	int i = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		if (i == n) {
			return view;
		}
		i++;
	}
	return NULL;
}

struct sweets_view *sweets_tabbar_view_at(
	struct sweets_workspace *workspace, double lx, double ly) {
	if (workspace == NULL || workspace->output == NULL) {
		return NULL;
	}
	// A per-group strip takes precedence over the monocle strip
	struct sweets_view *grouped =
		sweets_group_tabbar_view_at(workspace, lx, ly);
	if (grouped != NULL) {
		return grouped;
	}
	if (!sweets_workspace_tabs_active(workspace) ||
		!sweets_workspace_is_visible(workspace)) {
		return NULL;
	}
	struct sweets_compositor *compositor = workspace->output->compositor;
	const struct sweets_config *config = compositor->config;
	int count = count_tabs(compositor, workspace);
	struct wlr_box bar;
	if (count == 0 ||
		!tabbar_bar_box(config, workspace->output->usable_area, &bar)) {
		return NULL;
	}
	if (lx < bar.x || lx >= bar.x + bar.width || ly < bar.y ||
		ly >= bar.y + bar.height) {
		return NULL;
	}
	int index =
		sweets_tabbed_segment_index(bar, count, config->tabbar_gap, lx);
	return nth_tab(compositor, workspace, index);
}
