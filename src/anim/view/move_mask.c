#include "anim/view/move_mask.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/reveal_geometry.h"
#include "anim/view/move.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "scene/border.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool visible_target_blocker(
	struct sweets_view *view, struct sweets_view *other) {
	return other != view && other->scene_tree != NULL &&
	       other->scene_tree->node.enabled && other->revealed &&
	       !other->floating && !other->minimized &&
	       !other->close_requested && other->mode == SWEETS_VIEW_NORMAL &&
	       !other->move_anim.target_occluded;
}

static struct wlr_box resting_outer_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = view->tile_w + 2 * border,
		.height = view->tile_h + 2 * border,
	};
}

static struct wlr_box blocker_box(struct sweets_view *view) {
	return view->move_anim.active ? sweets_anim_move_visual_box(view)
				      : resting_outer_box(view);
}

static struct wlr_box visible_box(struct sweets_view *view) {
	struct wlr_box visible = sweets_anim_move_visual_box(view);
	struct sweets_view *other;
	wl_list_for_each (other, &view->workspace->views, link) {
		if (!visible_target_blocker(view, other)) {
			continue;
		}
		struct wlr_box blocker =
			sweets_reveal_blocker_with_gap(blocker_box(other),
				view->compositor->config->gap_inner);
		if (!sweets_reveal_visible_box(visible, blocker, &visible)) {
			return (struct wlr_box){0};
		}
	}
	return visible;
}

static void apply_content_mask(
	struct sweets_view *view, struct wlr_box visible, int border) {
	struct wlr_box content = {
		.x = border,
		.y = border,
		.width = view->move_anim.cur_w,
		.height = view->move_anim.cur_h,
	};
	struct wlr_box content_visible;
	bool shown = wlr_box_intersection(&content_visible, &content, &visible);
	if (view->move_anim.uses_saved_buffer) {
		struct wlr_box clip = {0};
		if (shown) {
			clip = (struct wlr_box){
				.x = content_visible.x - border,
				.y = content_visible.y - border,
				.width = content_visible.width,
				.height = content_visible.height,
			};
		}
		sweets_view_clip_saved_buffer_box(view, clip);
		return;
	}
	if (!shown) {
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

void sweets_anim_move_apply_target_mask(struct sweets_view *view) {
	if (view == NULL || !view->move_anim.active ||
		!view->move_anim.target_occluded ||
		view->surface_tree == NULL) {
		return;
	}
	struct wlr_box outer = sweets_anim_move_visual_box(view);
	struct wlr_box visible = visible_box(view);
	visible.x -= outer.x;
	visible.y -= outer.y;
	int border = sweets_border_width(view);
	sweets_border_set_content(
		view, view->move_anim.cur_w, view->move_anim.cur_h);
	sweets_border_clip(
		view, view->move_anim.cur_w, view->move_anim.cur_h, visible);
	apply_content_mask(view, visible, border);
}
