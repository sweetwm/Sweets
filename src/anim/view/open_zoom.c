#include "anim/view/open_zoom.h"

#include <math.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "scene/snapshot.h"
#include "shell/view/view.h"

static double clamp_scale(double scale) {
	if (scale < 0.01) {
		return 0.01;
	}
	if (scale > 2.0) {
		return 2.0;
	}
	return scale;
}

bool sweets_anim_open_zoom_begin(
	struct sweets_view *view, struct wlr_box source_box) {
	sweets_anim_open_zoom_finish(view);
	if (view == NULL || view->scene_tree == NULL ||
		view->scene_tree->node.parent == NULL ||
		source_box.width <= 0 || source_box.height <= 0) {
		return false;
	}
	view->open_anim.zoom_snapshot = sweets_scene_snapshot(
		&view->scene_tree->node, view->scene_tree->node.parent);
	if (view->open_anim.zoom_snapshot == NULL) {
		wlr_log(WLR_ERROR, "failed to capture window-open zoom");
		return false;
	}
	view->open_anim.zoom_source_box = source_box;
	view->open_anim.zoom_initial_scale =
		view->compositor->config->anim_window_open_initial_scale;
	wlr_scene_node_place_above(
		&view->open_anim.zoom_snapshot->node, &view->scene_tree->node);
	return true;
}

void sweets_anim_open_zoom_apply(struct sweets_view *view,
	struct wlr_box target_box, double progress,
	const struct wlr_box *clip) {
	if (view == NULL || view->open_anim.zoom_snapshot == NULL) {
		return;
	}
	double initial = view->open_anim.zoom_initial_scale;
	double scale = clamp_scale(initial + (1.0 - initial) * progress);
	int width = (int)lround(target_box.width * scale);
	int height = (int)lround(target_box.height * scale);
	if (width < 1) {
		width = 1;
	}
	if (height < 1) {
		height = 1;
	}
	struct wlr_box destination = {
		.x = target_box.x + (target_box.width - width) / 2,
		.y = target_box.y + (target_box.height - height) / 2,
		.width = width,
		.height = height,
	};
	sweets_scene_snapshot_set_box(view->open_anim.zoom_snapshot,
		&view->open_anim.zoom_source_box, &destination, clip);
}

void sweets_anim_open_zoom_finish(struct sweets_view *view) {
	if (view == NULL || view->open_anim.zoom_snapshot == NULL) {
		return;
	}
	wlr_scene_node_destroy(&view->open_anim.zoom_snapshot->node);
	view->open_anim.zoom_snapshot = NULL;
	view->open_anim.zoom_source_box = (struct wlr_box){0};
	view->open_anim.zoom_initial_scale = 0.0f;
}

struct wlr_scene_tree *sweets_anim_open_zoom_tree(struct sweets_view *view) {
	return view != NULL ? view->open_anim.zoom_snapshot : NULL;
}
