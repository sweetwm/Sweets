#include "anim/view/open_geometry.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/reveal_geometry.h"
#include "anim/view/move.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "scene/border.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void content_size(struct sweets_view *view, int *width, int *height) {
	*width = view->tile_w;
	*height = view->tile_h;
	if (view->floating || *width <= 0 || *height <= 0) {
		sweets_border_content_size(view, width, height);
	}
}

struct wlr_box sweets_anim_open_target_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	int width, height;
	content_size(view, &width, &height);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = width + 2 * border,
		.height = height + 2 * border,
	};
}

bool sweets_anim_open_coordinated_box(
	struct sweets_view *view, struct wlr_box *visible, double *progress) {
	*visible = sweets_anim_open_target_box(view);
	*progress = 1.0;
	bool coordinated = false;
	struct sweets_view *other;
	wl_list_for_each (other, &view->workspace->views, link) {
		if (other == view || !other->move_anim_active) {
			continue;
		}
		struct wlr_box blocker = sweets_reveal_blocker_with_gap(
			sweets_anim_move_visual_box(other),
			view->compositor->config->gap_inner);
		struct wlr_box overlap;
		if (!wlr_box_intersection(&overlap, visible, &blocker)) {
			continue;
		}
		coordinated = true;
		double other_progress = sweets_anim_move_progress(other);
		if (other_progress < *progress) {
			*progress = other_progress;
		}
		if (!sweets_reveal_visible_box(*visible, blocker, visible)) {
			*visible = (struct wlr_box){0};
		}
	}
	return coordinated;
}

void sweets_anim_open_restore_geometry(struct sweets_view *view) {
	if (view->surface_tree == NULL) {
		return;
	}
	int width, height;
	content_size(view, &width, &height);
	wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	sweets_border_set_content(view, width, height);
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x,
		.y = geo.y,
		.width = width,
		.height = height,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
}

void sweets_anim_open_apply_mask(
	struct sweets_view *view, struct wlr_box visible) {
	int border = sweets_border_width(view);
	int width, height;
	content_size(view, &width, &height);
	struct wlr_box outer = sweets_anim_open_target_box(view);
	visible.x -= outer.x;
	visible.y -= outer.y;
	sweets_border_set_content(view, width, height);
	sweets_border_clip(view, width, height, visible);

	struct wlr_box content = {
		.x = border,
		.y = border,
		.width = width,
		.height = height,
	};
	struct wlr_box content_visible;
	if (!wlr_box_intersection(&content_visible, &content, &visible)) {
		wlr_scene_node_set_enabled(&view->surface_tree->node, false);
		return;
	}
	wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x + content_visible.x - border,
		.y = geo.y + content_visible.y - border,
		.width = content_visible.width,
		.height = content_visible.height,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
}
