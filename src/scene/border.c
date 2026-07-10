#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/layout.h"
#include "scene/border.h"
#include "shell/view/view.h"

enum {
	BORDER_TOP,
	BORDER_BOTTOM,
	BORDER_LEFT,
	BORDER_RIGHT,
};

int sweets_border_width(struct sweets_view *view) {
	// Fullscreen and explicitly undecorated windows draw edge to edge
	if (view->mode == SWEETS_VIEW_FULLSCREEN || view->undecorated) {
		return 0;
	}
	const struct sweets_config *config = view->compositor->config;
	// Smart borders: a lone tiled window draws edge to edge too
	if (config->smart_borders && sweets_layout_view_is_sole_tiled(view)) {
		return 0;
	}
	return config->border_width;
}

void sweets_border_create(struct sweets_view *view) {
	const float *color = view->compositor->config->border_unfocused;
	for (int i = 0; i < 4; i++) {
		view->border[i] =
			wlr_scene_rect_create(view->scene_tree, 0, 0, color);
	}

	if (view->surface_tree != NULL) {
		int width = view->compositor->config->border_width;
		wlr_scene_node_set_position(
			&view->surface_tree->node, width, width);
	}
}

// Border rects wrap the client content box
void sweets_border_set_content(
	struct sweets_view *view, int content_w, int content_h) {
	int width = sweets_border_width(view);

	bool enabled = width > 0;
	for (int i = 0; i < 4; i++) {
		wlr_scene_node_set_enabled(&view->border[i]->node, enabled);
	}
	wlr_scene_node_set_position(&view->surface_tree->node, width, width);
	if (!enabled) {
		return;
	}

	if (content_w < 1) {
		content_w = 1;
	}
	if (content_h < 1) {
		content_h = 1;
	}
	int outer_w = content_w + 2 * width;
	int outer_h = content_h + 2 * width;

	wlr_scene_rect_set_size(view->border[BORDER_TOP], outer_w, width);
	wlr_scene_node_set_position(&view->border[BORDER_TOP]->node, 0, 0);
	wlr_scene_rect_set_size(view->border[BORDER_BOTTOM], outer_w, width);
	wlr_scene_node_set_position(
		&view->border[BORDER_BOTTOM]->node, 0, outer_h - width);
	wlr_scene_rect_set_size(view->border[BORDER_LEFT], width, content_h);
	wlr_scene_node_set_position(&view->border[BORDER_LEFT]->node, 0, width);
	wlr_scene_rect_set_size(view->border[BORDER_RIGHT], width, content_h);
	wlr_scene_node_set_position(
		&view->border[BORDER_RIGHT]->node, outer_w - width, width);
}

void sweets_border_set_focused(struct sweets_view *view, bool focused) {
	const struct sweets_config *config = view->compositor->config;
	// Focused wins; an unfocused window demanding attention shows urgent
	const float *color = focused	    ? config->border_focused
			     : view->urgent ? config->border_urgent
					    : config->border_unfocused;
	for (int i = 0; i < 4; i++) {
		wlr_scene_rect_set_color(view->border[i], color);
	}
}
