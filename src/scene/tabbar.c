#include "scene/tabbar.h"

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
#include "scene/text/text_buffer.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define TABBAR_TEXT_PAD 8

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
	}
}

void sweets_tabbar_destroy(struct sweets_workspace *workspace) {
	if (workspace->tabbar_tree != NULL) {
		wlr_scene_node_destroy(&workspace->tabbar_tree->node);
		workspace->tabbar_tree = NULL;
	}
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

static void draw_tab(struct sweets_workspace *ws, struct sweets_view *view,
	bool is_active, int x, int seg_w, int height, double scale) {
	const struct sweets_config *config = ws->output->compositor->config;
	// Active wins over urgent (focusing clears urgency), urgent over
	// inactive
	const float *bg = config->tabbar_inactive_bg;
	const float *fg = config->tabbar_inactive_fg;
	if (is_active) {
		bg = config->tabbar_active_bg;
		fg = config->tabbar_active_fg;
	} else if (view->urgent) {
		bg = config->tabbar_urgent_bg;
		fg = config->tabbar_urgent_fg;
	}

	struct wlr_scene_rect *rect =
		wlr_scene_rect_create(ws->tabbar_tree, seg_w, height, bg);
	if (rect != NULL) {
		wlr_scene_node_set_position(&rect->node, x, 0);
	}
	const char *title = sweets_view_title(view);
	struct wlr_scene_buffer *text = sweets_text_buffer_create(
		ws->tabbar_tree, title != NULL ? title : "",
		config->tabbar_font, seg_w, height, TABBAR_TEXT_PAD, scale, fg);
	if (text != NULL) {
		wlr_scene_node_set_position(&text->node, x, 0);
	}
}

void sweets_tabbar_update(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	if (sweets_layout_relayout_inflight(workspace)) {
		return;
	}
	if (workspace->output == NULL ||
		!sweets_workspace_tabs_active(workspace) ||
		!sweets_workspace_is_visible(workspace)) {
		hide(workspace);
		return;
	}

	struct sweets_compositor *compositor = workspace->output->compositor;
	int count = count_tabs(compositor, workspace);
	const struct sweets_config *config = compositor->config;
	struct wlr_box bar;
	if (count == 0 ||
		!tabbar_bar_box(config, workspace->output->usable_area, &bar)) {
		hide(workspace);
		return;
	}

	if (workspace->tabbar_tree == NULL) {
		workspace->tabbar_tree = wlr_scene_tree_create(
			sweets_workspace_normal_tree(workspace));
		if (workspace->tabbar_tree == NULL) {
			return;
		}
	}
	clear_children(workspace->tabbar_tree);
	wlr_scene_node_set_position(
		&workspace->tabbar_tree->node, bar.x, bar.y);

	struct sweets_view *active = active_tab(compositor, workspace);
	double scale = workspace->output->wlr_output->scale;
	int gap = sweets_tabbed_effective_gap(
		bar.width, count, config->tabbar_gap);
	int seg_w = (bar.width - (count - 1) * gap) / count;
	// Each tab advances by its width plus the trailing gap
	int stride = seg_w + gap;

	int index = 0;
	int x = 0;
	struct sweets_view *view;
	// NOLINTBEGIN(clang-analyzer-core.NullDereference) wl_list_for_each FP
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		// Last tab absorbs the rounding remainder to the bar's edge
		int w = index == count - 1 ? bar.width - x : seg_w;
		draw_tab(workspace, view, view == active, x, w, bar.height,
			scale);
		x += stride;
		index++;
	}
	// NOLINTEND(clang-analyzer-core.NullDereference)

	// Draw the strip above the tiled window content
	wlr_scene_node_raise_to_top(&workspace->tabbar_tree->node);
	wlr_scene_node_set_enabled(&workspace->tabbar_tree->node, true);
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
	if (workspace == NULL || workspace->output == NULL ||
		!sweets_workspace_tabs_active(workspace) ||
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
