#include "scene/tabbar.h"

#include <stdint.h>
#include <stdlib.h>
#include <string.h>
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
	// Force a rebuild next time the strips become visible
	workspace->group_bars_drawn = false;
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
	workspace->group_bars_drawn = false;
}

// FNV-1a over raw bytes, folded into a running 64-bit hash
static void hash_bytes(uint64_t *h, const void *data, size_t len) {
	const unsigned char *p = (const unsigned char *)data;
	for (size_t i = 0; i < len; i++) {
		*h ^= p[i];
		*h *= 1099511628211ULL;
	}
}

static void hash_str(uint64_t *h, const char *s) {
	size_t len = s != NULL ? strlen(s) : 0;
	hash_bytes(h, &len, sizeof(len));
	if (len != 0) {
		hash_bytes(h, s, len);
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

static bool group_slot_visible(struct sweets_group *group) {
	struct sweets_view *active = sweets_group_active(group);
	return active != NULL && active->scene_tree->node.enabled;
}

static bool group_bar_box(struct sweets_workspace *workspace,
	struct sweets_group *group, struct wlr_box *out) {
	const struct sweets_config *config =
		workspace->output->compositor->config;
	return sweets_tabbed_bar_box(group->slot, 0, config->tabbar_content_gap,
		config->tabbar_height, out);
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

static uint64_t compute_signature(
	struct sweets_workspace *workspace, double scale) {
	const struct sweets_config *config =
		workspace->output->compositor->config;
	uint64_t h = 1469598103934665603ULL;
	hash_bytes(&h, &scale, sizeof(scale));
	hash_bytes(&h, &config->tabbar_content_gap,
		sizeof(config->tabbar_content_gap));
	hash_bytes(&h, &config->tabbar_height, sizeof(config->tabbar_height));
	hash_bytes(&h, &config->tabbar_gap, sizeof(config->tabbar_gap));
	hash_str(&h, config->tabbar_font);
	hash_bytes(
		&h, config->tabbar_active_bg, sizeof(config->tabbar_active_bg));
	hash_bytes(
		&h, config->tabbar_active_fg, sizeof(config->tabbar_active_fg));
	hash_bytes(&h, config->tabbar_inactive_bg,
		sizeof(config->tabbar_inactive_bg));
	hash_bytes(&h, config->tabbar_inactive_fg,
		sizeof(config->tabbar_inactive_fg));
	hash_bytes(
		&h, config->tabbar_urgent_bg, sizeof(config->tabbar_urgent_bg));
	hash_bytes(
		&h, config->tabbar_urgent_fg, sizeof(config->tabbar_urgent_fg));

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		struct sweets_group *group = view->group;
		if (group == NULL || view != sweets_group_first(group)) {
			continue;
		}
		struct wlr_box bar;
		bool ok = group_bar_box(workspace, group, &bar);
		bool visible = group_slot_visible(group);
		hash_bytes(&h, &ok, sizeof(ok));
		hash_bytes(&h, &visible, sizeof(visible));
		hash_bytes(&h, &bar, sizeof(bar));
		struct sweets_view *active = sweets_group_active(group);
		struct sweets_view *m;
		wl_list_for_each (m, &workspace->views, link) {
			if (m->group != group) {
				continue;
			}
			hash_str(&h, sweets_view_title(m));
			unsigned char flags =
				(m->urgent ? 1u : 0u) | (m == active ? 2u : 0u);
			hash_bytes(&h, &flags, sizeof(flags));
		}
	}
	return h;
}

static void update(
	struct sweets_workspace *workspace, bool settle, bool force) {
	if (workspace == NULL || workspace->output == NULL) {
		return;
	}
	if (!settle && !force && sweets_layout_relayout_inflight(workspace)) {
		return;
	}
	if ((!force && !sweets_workspace_is_visible(workspace)) ||
		!sweets_group_workspace_has(workspace)) {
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

	double scale = workspace->output->wlr_output->scale;
	uint64_t sig = compute_signature(workspace, scale);
	if (workspace->group_bars_drawn && workspace->group_bars_sig == sig) {
		return;
	}

	clear_children(workspace->group_bars_tree);
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		struct sweets_group *group = view->group;
		// Draw each visible group once, at its first member
		if (group != NULL && view == sweets_group_first(group) &&
			group_slot_visible(group)) {
			draw_group(workspace, group, scale);
		}
	}
	// Strips sit above the tiled window content
	wlr_scene_node_raise_to_top(&workspace->group_bars_tree->node);
	wlr_scene_node_set_enabled(&workspace->group_bars_tree->node, true);
	workspace->group_bars_sig = sig;
	workspace->group_bars_drawn = true;
}

void sweets_tabbar_update(struct sweets_workspace *workspace) {
	update(workspace, false, false);
}

void sweets_tabbar_settle(struct sweets_workspace *workspace) {
	update(workspace, true, false);
}

void sweets_tabbar_show(struct sweets_workspace *workspace) {
	update(workspace, false, true);
}

static struct sweets_group *group_at_bar(
	struct sweets_workspace *workspace, int bx, int by) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		struct sweets_group *group = view->group;
		if (group == NULL || view != sweets_group_first(group)) {
			continue;
		}
		struct wlr_box bar;
		if (group_bar_box(workspace, group, &bar) && bar.x == bx &&
			bar.y == by) {
			return group;
		}
	}
	return NULL;
}

void sweets_tabbar_slide_clip(
	struct sweets_workspace *workspace, struct wlr_box ob) {
	if (workspace == NULL || workspace->group_bars_tree == NULL) {
		return;
	}
	const struct sweets_config *config =
		workspace->output->compositor->config;
	int gx = workspace->group_bars_tree->node.x;
	int gy = workspace->group_bars_tree->node.y;
	struct wlr_scene_node *bn;
	wl_list_for_each (bn, &workspace->group_bars_tree->children, link) {
		if (bn->type != WLR_SCENE_NODE_TREE) {
			continue;
		}
		struct sweets_group *group =
			group_at_bar(workspace, bn->x, bn->y);
		if (group == NULL) {
			continue;
		}
		struct wlr_scene_tree *bar_tree =
			wl_container_of(bn, bar_tree, node);
		struct wlr_box bar;
		if (!group_bar_box(workspace, group, &bar)) {
			continue;
		}
		sweets_tab_strip_clip(bar_tree, bar, (int)group->member_count,
			config, gx + bn->x, gy + bn->y, ob);
	}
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
