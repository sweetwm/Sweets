#include "scene/snapshot.h"

#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/transform.h>

enum snapshot_item_type {
	SNAPSHOT_ITEM_BUFFER,
	SNAPSHOT_ITEM_RECT,
};

struct snapshot_item {
	struct wl_list link;
	enum snapshot_item_type type;
	struct wlr_scene_node *node;
	int x, y, width, height;
	struct wlr_fbox source;
	pixman_region32_t opaque;
};

struct snapshot_state {
	const void *marker;
	struct wlr_scene_node *node;
	struct wl_list items;
	struct wl_listener destroy;
};

static const char snapshot_marker;

static void snapshot_handle_destroy(struct wl_listener *listener, void *data) {
	struct snapshot_state *state =
		wl_container_of(listener, state, destroy);
	(void)data;
	state->node->data = NULL;
	struct snapshot_item *item, *tmp;
	wl_list_for_each_safe (item, tmp, &state->items, link) {
		wl_list_remove(&item->link);
		if (item->type == SNAPSHOT_ITEM_BUFFER) {
			pixman_region32_fini(&item->opaque);
		}
		free(item);
	}
	wl_list_remove(&state->destroy.link);
	free(state);
}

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

static struct snapshot_item *snapshot_item_create(struct snapshot_state *state,
	enum snapshot_item_type type, struct wlr_scene_node *node, int x, int y,
	int width, int height) {
	struct snapshot_item *item = calloc(1, sizeof(*item));
	if (item == NULL) {
		return NULL;
	}
	item->type = type;
	item->node = node;
	item->x = x;
	item->y = y;
	item->width = width;
	item->height = height;
	wl_list_insert(&state->items, &item->link);
	return item;
}

// Flatten enabled scene nodes into a temporary tree
static bool snapshot_node(struct wlr_scene_node *node, int lx, int ly,
	struct wlr_scene_tree *snapshot, struct snapshot_state *state) {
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
			if (!snapshot_node(child, lx, ly, snapshot, state)) {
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
		return snapshot_item_create(state, SNAPSHOT_ITEM_RECT,
			       &copy->node, lx, ly, rect->width,
			       rect->height) != NULL;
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
		int width = copy->dst_width;
		int height = copy->dst_height;
		if (width <= 0 || height <= 0) {
			width = source->width;
			height = source->height;
			wlr_output_transform_coords(
				copy->transform, &width, &height);
		}
		struct snapshot_item *item =
			snapshot_item_create(state, SNAPSHOT_ITEM_BUFFER,
				&copy->node, lx, ly, width, height);
		if (item == NULL) {
			return false;
		}
		item->source = copy->src_box;
		if (wlr_fbox_empty(&item->source)) {
			item->source = (struct wlr_fbox){
				.width = source->width,
				.height = source->height,
			};
		}
		pixman_region32_init(&item->opaque);
		pixman_region32_copy(&item->opaque, &copy->opaque_region);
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
	struct snapshot_state *state = calloc(1, sizeof(*state));
	if (state == NULL) {
		wlr_scene_node_destroy(&snapshot->node);
		return NULL;
	}
	state->marker = &snapshot_marker;
	state->node = &snapshot->node;
	wl_list_init(&state->items);
	state->destroy.notify = snapshot_handle_destroy;
	wl_signal_add(&snapshot->node.events.destroy, &state->destroy);
	snapshot->node.data = state;

	wlr_scene_node_set_enabled(&snapshot->node, false);
	if (!snapshot_node(node, 0, 0, snapshot, state)) {
		wlr_scene_node_destroy(&snapshot->node);
		return NULL;
	}
	wlr_scene_node_set_enabled(&snapshot->node, true);
	return snapshot;
}

static struct snapshot_state *snapshot_state_from_tree(
	struct wlr_scene_tree *snapshot) {
	if (snapshot == NULL || snapshot->node.data == NULL) {
		return NULL;
	}
	struct snapshot_state *state = snapshot->node.data;
	return state->marker == &snapshot_marker ? state : NULL;
}

static bool intersect_item(const struct snapshot_item *item,
	const struct wlr_box *clip, struct wlr_box *intersection) {
	struct wlr_box box = {
		.x = item->x,
		.y = item->y,
		.width = item->width,
		.height = item->height,
	};
	return clip == NULL ? (*intersection = box, true)
			    : wlr_box_intersection(intersection, &box, clip);
}

static void clip_buffer_item(
	struct snapshot_item *item, const struct wlr_box *intersection) {
	struct wlr_scene_buffer *buffer =
		wlr_scene_buffer_from_node(item->node);
	int crop_x = intersection->x - item->x;
	int crop_y = intersection->y - item->y;
	struct wlr_fbox source = item->source;
	int buffer_width = buffer->buffer->width;
	int buffer_height = buffer->buffer->height;
	wlr_fbox_transform(&source, &source, buffer->transform, buffer_width,
		buffer_height);
	source.x += (double)crop_x * source.width / item->width;
	source.y += (double)crop_y * source.height / item->height;
	source.width *= (double)intersection->width / item->width;
	source.height *= (double)intersection->height / item->height;
	wlr_fbox_transform(&source, &source,
		wlr_output_transform_invert(buffer->transform), buffer_width,
		buffer_height);
	pixman_region32_t opaque;
	pixman_region32_init(&opaque);
	pixman_region32_copy(&opaque, &item->opaque);
	pixman_region32_translate(&opaque, -crop_x, -crop_y);
	pixman_region32_intersect_rect(&opaque, &opaque, 0, 0,
		intersection->width, intersection->height);

	wlr_scene_node_set_position(
		item->node, intersection->x, intersection->y);
	wlr_scene_buffer_set_source_box(buffer, &source);
	wlr_scene_buffer_set_dest_size(
		buffer, intersection->width, intersection->height);
	wlr_scene_buffer_set_opaque_region(buffer, &opaque);
	pixman_region32_fini(&opaque);
}

void sweets_scene_snapshot_set_clip(
	struct wlr_scene_tree *snapshot, const struct wlr_box *clip) {
	struct snapshot_state *state = snapshot_state_from_tree(snapshot);
	if (state == NULL) {
		return;
	}
	struct snapshot_item *item;
	wl_list_for_each (item, &state->items, link) {
		struct wlr_box intersection;
		bool visible = intersect_item(item, clip, &intersection);
		wlr_scene_node_set_enabled(item->node, visible);
		if (!visible) {
			continue;
		}
		if (item->type == SNAPSHOT_ITEM_RECT) {
			struct wlr_scene_rect *rect =
				wlr_scene_rect_from_node(item->node);
			wlr_scene_node_set_position(
				item->node, intersection.x, intersection.y);
			wlr_scene_rect_set_size(
				rect, intersection.width, intersection.height);
			continue;
		}
		clip_buffer_item(item, &intersection);
	}
}
