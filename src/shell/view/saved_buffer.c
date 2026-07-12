#include "shell/view/saved_buffer.h"

#include <wlr/types/wlr_scene.h>

#include "scene/snapshot.h"
#include "shell/view/view.h"

bool sweets_view_save_buffer(struct sweets_view *view) {
	if (view->saved_buffer != NULL) {
		return true;
	}
	if (view->surface_tree == NULL) {
		return false;
	}

	// Snapshot under the view's own tree so it tracks the view's position
	// and occlusion; the surface offset is captured, so no double offset
	view->saved_buffer = sweets_scene_snapshot(
		&view->surface_tree->node, view->scene_tree);
	if (view->saved_buffer == NULL) {
		return false;
	}
	struct wlr_box geometry = sweets_view_geometry(view);
	view->saved_buffer_surface_x = view->surface_tree->node.x;
	view->saved_buffer_surface_y = view->surface_tree->node.y;
	view->saved_buffer_x = view->saved_buffer_surface_x + geometry.x;
	view->saved_buffer_y = view->saved_buffer_surface_y + geometry.y;

	// Sit directly above the live surface, below the borders
	wlr_scene_node_place_above(
		&view->saved_buffer->node, &view->surface_tree->node);
	wlr_scene_node_set_enabled(&view->surface_tree->node, false);
	return true;
}

void sweets_view_clip_saved_buffer(
	struct sweets_view *view, int width, int height) {
	if (view->saved_buffer == NULL) {
		return;
	}
	wlr_scene_node_set_position(&view->saved_buffer->node,
		view->surface_tree->node.x - view->saved_buffer_surface_x,
		view->surface_tree->node.y - view->saved_buffer_surface_y);
	struct wlr_box clip = {
		.x = view->saved_buffer_x,
		.y = view->saved_buffer_y,
		.width = width,
		.height = height,
	};
	sweets_scene_snapshot_set_clip(view->saved_buffer, &clip);
}

void sweets_view_remove_saved_buffer(struct sweets_view *view) {
	if (view->saved_buffer == NULL) {
		return;
	}
	wlr_scene_node_destroy(&view->saved_buffer->node);
	view->saved_buffer = NULL;
	if (view->surface_tree != NULL) {
		wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	}
}

bool sweets_view_has_saved_buffer(struct sweets_view *view) {
	return view->saved_buffer != NULL;
}
