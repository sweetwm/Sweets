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
	// The XDG scene tree already cancels the window-geometry offset
	view->saved_buffer_x = view->saved_buffer_surface_x;
	view->saved_buffer_y = view->saved_buffer_surface_y;
	view->saved_buffer_scale_source = (struct wlr_box){
		.x = view->saved_buffer_surface_x,
		.y = view->saved_buffer_surface_y,
		.width = geometry.width > 0 ? geometry.width : view->tile_w,
		.height = geometry.height > 0 ? geometry.height : view->tile_h,
	};

	// Sit directly above the live surface, below the borders
	wlr_scene_node_place_above(
		&view->saved_buffer->node, &view->surface_tree->node);
	wlr_scene_node_set_enabled(&view->surface_tree->node, false);
	return true;
}

bool sweets_view_save_hidden_buffer(struct sweets_view *view) {
	if (view == NULL || view->surface_tree == NULL) {
		return false;
	}
	bool was_enabled = view->surface_tree->node.enabled;
	if (!was_enabled) {
		wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	}
	bool saved = sweets_view_save_buffer(view);
	if (!saved && !was_enabled) {
		wlr_scene_node_set_enabled(&view->surface_tree->node, false);
	}
	return saved;
}

void sweets_view_clip_saved_buffer(
	struct sweets_view *view, int width, int height) {
	if (view->saved_buffer == NULL) {
		return;
	}
	if (width <= 0 || height <= 0) {
		wlr_scene_node_set_enabled(&view->saved_buffer->node, false);
		return;
	}
	wlr_scene_node_set_enabled(&view->saved_buffer->node, true);
	wlr_scene_node_set_position(&view->saved_buffer->node,
		view->surface_tree->node.x - view->saved_buffer_surface_x,
		view->surface_tree->node.y - view->saved_buffer_surface_y);
	struct wlr_box clip = {
		.x = view->saved_buffer_x,
		.y = view->saved_buffer_y,
		.width = width,
		.height = height,
	};
	sweets_scene_snapshot_set_clip_shape(view->saved_buffer, &clip, &clip);
}

void sweets_view_clip_saved_buffer_box(
	struct sweets_view *view, struct wlr_box box) {
	if (view->saved_buffer == NULL) {
		return;
	}
	if (box.width <= 0 || box.height <= 0) {
		wlr_scene_node_set_enabled(&view->saved_buffer->node, false);
		return;
	}
	wlr_scene_node_set_enabled(&view->saved_buffer->node, true);
	wlr_scene_node_set_position(&view->saved_buffer->node,
		view->surface_tree->node.x - view->saved_buffer_surface_x,
		view->surface_tree->node.y - view->saved_buffer_surface_y);
	struct wlr_box clip = {
		.x = view->saved_buffer_x + box.x,
		.y = view->saved_buffer_y + box.y,
		.width = box.width,
		.height = box.height,
	};
	sweets_scene_snapshot_set_clip(view->saved_buffer, &clip);
}

void sweets_view_scale_saved_buffer(
	struct sweets_view *view, int width, int height) {
	if (view->saved_buffer == NULL || width <= 0 || height <= 0 ||
		view->saved_buffer_scale_source.width <= 0 ||
		view->saved_buffer_scale_source.height <= 0) {
		return;
	}
	wlr_scene_node_set_enabled(&view->saved_buffer->node, true);
	wlr_scene_node_set_position(&view->saved_buffer->node,
		view->surface_tree->node.x - view->saved_buffer_surface_x,
		view->surface_tree->node.y - view->saved_buffer_surface_y);
	struct wlr_box destination = view->saved_buffer_scale_source;
	destination.width = width;
	destination.height = height;
	sweets_scene_snapshot_set_box(view->saved_buffer,
		&view->saved_buffer_scale_source, &destination, &destination);
}

void sweets_view_remove_saved_buffer(struct sweets_view *view) {
	if (view->saved_buffer == NULL) {
		return;
	}
	wlr_scene_node_destroy(&view->saved_buffer->node);
	view->saved_buffer = NULL;
	view->saved_buffer_scale_source = (struct wlr_box){0};
	if (view->surface_tree != NULL) {
		wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	}
}

bool sweets_view_has_saved_buffer(struct sweets_view *view) {
	return view->saved_buffer != NULL;
}
