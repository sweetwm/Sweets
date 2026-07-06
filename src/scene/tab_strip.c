#include "scene/tab_strip.h"

#include <wlr/types/wlr_scene.h>

#include "config/config.h"
#include "layout/geometry/tabbed.h"
#include "scene/text/text_buffer.h"
#include "shell/view/view.h"

#define TABBAR_TEXT_PAD 8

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
	// Each tab advances by its width plus the trailing gap
	int stride = seg_w + gap;
	int x = 0;
	for (int i = 0; i < count; i++) {
		// Last tab absorbs the rounding remainder to the bar's edge
		int w = i == count - 1 ? bar.width - x : seg_w;
		draw_tab(tree, config, views[i], views[i] == active, x, w,
			bar.height, scale);
		x += stride;
	}
}
