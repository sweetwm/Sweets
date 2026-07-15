#include "anim/workspace/slide_clip.h"

#include <wlr/types/wlr_scene.h>

#include "scene/border.h"
#include "shell/view/view.h"

static int imax(int a, int b) {
	return a > b ? a : b;
}

void sweets_ws_slide_clip_capture(struct sweets_view *view) {
	if (!view->floating && view->tile_w > 0) {
		view->slide_content_w = view->tile_w;
		view->slide_content_h = view->tile_h;
	} else {
		sweets_border_content_size(
			view, &view->slide_content_w, &view->slide_content_h);
	}
}

void sweets_ws_slide_clip_view(
	struct sweets_view *view, struct wlr_box output) {
	if (view->surface_tree == NULL) {
		return;
	}
	int border = sweets_border_width(view);
	int nx = view->scene_tree->node.x;
	int ny = view->scene_tree->node.y;
	int content_w = view->slide_content_w;
	int content_h = view->slide_content_h;
	int outer_w = content_w + 2 * border;
	int outer_h = content_h + 2 * border;

	int over_l = imax(0, output.x - nx);
	int over_t = imax(0, output.y - ny);
	int over_r = imax(0, (nx + outer_w) - (output.x + output.width));
	int over_b = imax(0, (ny + outer_h) - (output.y + output.height));

	// Content cut past the border on each edge
	int cut_l = imax(0, over_l - border);
	int cut_r = imax(0, over_r - border);
	int cut_t = imax(0, over_t - border);
	int cut_b = imax(0, over_b - border);
	int visible_w = content_w - cut_l - cut_r;
	int visible_h = content_h - cut_t - cut_b;

	if (visible_w <= 0 || visible_h <= 0) {
		if (view->scene_tree->node.enabled) {
			view->slide_off = true;
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, false);
		}
		return;
	}
	if (view->slide_off) {
		view->slide_off = false;
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	}
	if (!view->scene_tree->node.enabled) {
		return;
	}

	bool tiled = !view->floating && view->tile_w > 0 && view->tile_h > 0;
	if ((over_l | over_t | over_r | over_b) == 0 && !tiled) {
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);
	} else {
		struct wlr_box geometry = sweets_view_geometry(view);
		struct wlr_box clip = {
			.x = geometry.x + cut_l,
			.y = geometry.y + cut_t,
			.width = visible_w,
			.height = visible_h,
		};
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, &clip);
	}

	struct wlr_box visible = {
		.x = over_l,
		.y = over_t,
		.width = outer_w - over_l - over_r,
		.height = outer_h - over_t - over_b,
	};
	sweets_border_clip(view, content_w, content_h, visible);
}
