#include "scene/snapshot.h"

#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>

// Visual snapshots must never win hit tests
static bool never_accepts_input(
	struct wlr_scene_buffer *buffer, double *sx, double *sy) {
	return false;
}

static void copy_buffer_state(
	struct wlr_scene_buffer *dst, struct wlr_scene_buffer *src) {
	if (src->dst_width > 0 && src->dst_height > 0) {
		wlr_scene_buffer_set_dest_size(
			dst, src->dst_width, src->dst_height);
	}
	if (src->src_box.width > 0 && src->src_box.height > 0) {
		wlr_scene_buffer_set_source_box(dst, &src->src_box);
	}
	wlr_scene_buffer_set_opaque_region(dst, &src->opaque_region);
	wlr_scene_buffer_set_transform(dst, src->transform);
	wlr_scene_buffer_set_filter_mode(dst, src->filter_mode);
	wlr_scene_buffer_set_opacity(dst, src->opacity);
	wlr_scene_buffer_set_transfer_function(dst, src->transfer_function);
	wlr_scene_buffer_set_primaries(dst, src->primaries);
	wlr_scene_buffer_set_color_encoding(dst, src->color_encoding);
	wlr_scene_buffer_set_color_range(dst, src->color_range);
}

static struct wlr_buffer *snapshot_buffer_source(
	struct wlr_scene_buffer *scene_buffer) {
	struct wlr_scene_surface *scene_surface =
		wlr_scene_surface_try_from_buffer(scene_buffer);
	if (scene_surface != NULL && scene_surface->surface->buffer != NULL) {
		return &scene_surface->surface->buffer->base;
	}
	return scene_buffer->buffer;
}

// Flatten enabled scene nodes into a temporary tree
static bool snapshot_node(struct wlr_scene_node *node, int lx, int ly,
	struct wlr_scene_tree *snapshot) {
	if (!node->enabled) {
		return true;
	}

	lx += node->x;
	ly += node->y;

	switch (node->type) {
	case WLR_SCENE_NODE_TREE: {
		struct wlr_scene_tree *tree = wlr_scene_tree_from_node(node);
		struct wlr_scene_node *child;
		wl_list_for_each (child, &tree->children, link) {
			if (!snapshot_node(child, lx, ly, snapshot)) {
				return false;
			}
		}
		return true;
	}
	case WLR_SCENE_NODE_RECT: {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(node);
		struct wlr_scene_rect *copy = wlr_scene_rect_create(
			snapshot, rect->width, rect->height, rect->color);
		if (copy == NULL) {
			return false;
		}
		wlr_scene_node_set_position(&copy->node, lx, ly);
		return true;
	}
	case WLR_SCENE_NODE_BUFFER: {
		struct wlr_scene_buffer *buffer =
			wlr_scene_buffer_from_node(node);
		struct wlr_buffer *source = snapshot_buffer_source(buffer);
		if (source == NULL) {
			return true;
		}
		struct wlr_scene_buffer *copy =
			wlr_scene_buffer_create(snapshot, source);
		if (copy == NULL) {
			return false;
		}
		copy_buffer_state(copy, buffer);
		copy->point_accepts_input = never_accepts_input;
		wlr_scene_node_set_position(&copy->node, lx, ly);
		return true;
	}
	}

	return true;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	struct wlr_scene_tree *snapshot = wlr_scene_tree_create(parent);
	if (snapshot == NULL) {
		return NULL;
	}

	wlr_scene_node_set_enabled(&snapshot->node, false);
	if (!snapshot_node(node, 0, 0, snapshot)) {
		wlr_scene_node_destroy(&snapshot->node);
		return NULL;
	}
	wlr_scene_node_set_enabled(&snapshot->node, true);
	return snapshot;
}
