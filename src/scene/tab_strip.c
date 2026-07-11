#include "scene/tab_strip.h"

#include <wlr/types/wlr_scene.h>

#include "config/config.h"
#include "layout/geometry/tabbed.h"
#include "scene/text/text_buffer.h"
#include "shell/view/view.h"

#define TABBAR_TEXT_PAD 8

// Local box of tab `i` within the bar; single source of truth for draw + clip
static struct wlr_box tab_local_box(struct wlr_box bar, int count, int i,
	const struct sweets_config *config) {
	int gap = sweets_tabbed_effective_gap(
		bar.width, count, config->tabbar_gap);
	int seg_w = (bar.width - (count - 1) * gap) / count;
	int stride = seg_w + gap;
	int x = i * stride;
	// Last tab absorbs the rounding remainder to the bar's edge
	int w = i == count - 1 ? bar.width - x : seg_w;
	return (struct wlr_box){
		.x = x, .y = 0, .width = w, .height = bar.height};
}

static void draw_tab(struct wlr_scene_tree *tree,
	const struct sweets_config *config, struct sweets_view *view,
	bool is_active, int x, int seg_w, int height, double scale) {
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
		wlr_scene_rect_create(tree, seg_w, height, bg);
	if (rect != NULL) {
		wlr_scene_node_set_position(&rect->node, x, 0);
	}
	const char *title = sweets_view_title(view);
	struct wlr_scene_buffer *text = sweets_text_buffer_create(tree,
		title != NULL ? title : "", config->tabbar_font, seg_w, height,
		TABBAR_TEXT_PAD, scale, fg);
	if (text != NULL) {
		wlr_scene_node_set_position(&text->node, x, 0);
	}
}

void sweets_tab_strip_draw(struct wlr_scene_tree *tree, struct wlr_box bar,
	struct sweets_view **views, int count, struct sweets_view *active,
	const struct sweets_config *config, double scale) {
	if (count <= 0 || bar.width <= 0) {
		return;
	}
	int gap = sweets_tabbed_effective_gap(
		bar.width, count, config->tabbar_gap);
	int seg_w = (bar.width - (count - 1) * gap) / count;
	if (seg_w <= 0) {
		return;
	}
	for (int i = 0; i < count; i++) {
		struct wlr_box t = tab_local_box(bar, count, i, config);
		draw_tab(tree, config, views[i], views[i] == active, t.x,
			t.width, t.height, scale);
	}
}

// Clamp a tab's rect to its visible portion within `ob`; hide the title text
// while the tab is partly clipped so glyphs are not cut mid-slide
static void clamp_tab(struct wlr_scene_node *rect, struct wlr_scene_node *text,
	int ox, int oy, struct wlr_box local, struct wlr_box ob) {
	struct wlr_box tab = {.x = ox + local.x,
		.y = oy + local.y,
		.width = local.width,
		.height = local.height};
	struct wlr_box vis;
	bool ok = wlr_box_intersection(&vis, &tab, &ob);
	if (rect != NULL && rect->type == WLR_SCENE_NODE_RECT) {
		struct wlr_scene_rect *r = wl_container_of(rect, r, node);
		if (ok) {
			wlr_scene_node_set_position(
				&r->node, vis.x - ox, vis.y - oy);
			wlr_scene_rect_set_size(r, vis.width, vis.height);
		}
		wlr_scene_node_set_enabled(&r->node, ok);
	}
	if (text != NULL && text->type == WLR_SCENE_NODE_BUFFER) {
		bool full = ok && vis.width == tab.width &&
			    vis.height == tab.height;
		wlr_scene_node_set_enabled(text, full);
	}
}

void sweets_tab_strip_clip(struct wlr_scene_tree *tree, struct wlr_box bar,
	int count, const struct sweets_config *config, int origin_x,
	int origin_y, struct wlr_box ob) {
	if (count <= 0 || bar.width <= 0) {
		return;
	}
	int gap = sweets_tabbed_effective_gap(
		bar.width, count, config->tabbar_gap);
	if ((bar.width - (count - 1) * gap) / count <= 0) {
		return;
	}
	// Children are (rect, text) pairs in tab order, matching draw
	struct wl_list *cursor = tree->children.next;
	for (int i = 0; i < count; i++) {
		if (cursor == &tree->children) {
			break;
		}
		struct wlr_scene_node *rect =
			wl_container_of(cursor, rect, link);
		cursor = cursor->next;
		struct wlr_scene_node *text = NULL;
		if (cursor != &tree->children) {
			text = wl_container_of(cursor, text, link);
			cursor = cursor->next;
		}
		struct wlr_box t = tab_local_box(bar, count, i, config);
		clamp_tab(rect, text, origin_x, origin_y, t, ob);
	}
}
