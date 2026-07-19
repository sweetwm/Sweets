#include "scene/snapshot.h"

#include <stdlib.h>
#include <string.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/transform.h>

#include "scene/snapshot_internal.h"

static const char snapshot_marker;

static void snapshot_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_snapshot_state *state =
		wl_container_of(listener, state, destroy);
	(void)data;
	state->node->data = NULL;
	struct sweets_snapshot_item *item, *tmp;
	wl_list_for_each_safe (item, tmp, &state->items, link) {
		wl_list_remove(&item->link);
		if (item->type == SWEETS_SNAPSHOT_ITEM_BUFFER) {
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

static struct sweets_snapshot_item *snapshot_item_create(
	struct sweets_snapshot_state *state,
	enum sweets_snapshot_item_type type, struct wlr_scene_node *node, int x,
	int y, int width, int height) {
	struct sweets_snapshot_item *item = calloc(1, sizeof(*item));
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

#ifdef SWEETS_RADIUS_SPIKE
static bool buffer_rounded_shape(struct wlr_scene_node *node, int width,
	int height, struct wlr_box *box, float *radius) {
	int offset_x = node->x;
	int offset_y = node->y;
	struct wlr_scene_tree *tree = node->parent;
	while (tree != NULL) {
		if (tree->rounded_clip_override) {
			if (!tree->rounded_clip_enabled) {
				return false;
			}
			*box = tree->rounded_clip;
			box->x -= offset_x;
			box->y -= offset_y;
			*radius = tree->rounded_clip_radius;
			return true;
		}
		offset_x += tree->node.x;
		offset_y += tree->node.y;
		tree = tree->node.parent;
	}

	struct wlr_scene_buffer *buffer = wlr_scene_buffer_from_node(node);
	if (buffer->corner_radius <= 0.0f) {
		return false;
	}
	*box = buffer->corner_clip;
	if (box->width <= 0 || box->height <= 0) {
		*box = (struct wlr_box){.width = width, .height = height};
	}
	*radius = buffer->corner_radius;
	return true;
}

static void snapshot_item_capture_shape(
	struct sweets_snapshot_item *item, struct wlr_scene_node *source) {
	struct wlr_box local = {0};
	float radius = 0.0f;
	float border_width = 0.0f;
	bool border_underlay = false;
	if (source->type == WLR_SCENE_NODE_RECT) {
		struct wlr_scene_rect *rect = wlr_scene_rect_from_node(source);
		if (rect->corner_radius <= 0.0f) {
			return;
		}
		local = rect->corner_clip;
		radius = rect->corner_radius;
		border_width = rect->border_width;
		border_underlay = rect->rounded_border_underlay;
	} else if (source->type == WLR_SCENE_NODE_BUFFER) {
		if (!buffer_rounded_shape(source, item->width, item->height,
			    &local, &radius)) {
			return;
		}
	} else {
		return;
	}

	item->rounded = true;
	item->corner_box = local;
	item->corner_box.x += item->x;
	item->corner_box.y += item->y;
	item->corner_radius = radius;
	item->border_width = border_width;
	item->rounded_border_underlay = border_underlay;
	if (item->type == SWEETS_SNAPSHOT_ITEM_RECT) {
		struct wlr_scene_rect *rect =
			wlr_scene_rect_from_node(item->node);
		wlr_scene_rect_set_rounded_border_box(
			rect, &local, radius, border_width);
		wlr_scene_rect_set_rounded_border_underlay(
			rect, border_underlay);
	} else {
		wlr_scene_buffer_set_rounded_clip(
			wlr_scene_buffer_from_node(item->node), &local, radius);
	}
}
#else
static void snapshot_item_capture_shape(
	struct sweets_snapshot_item *item, struct wlr_scene_node *source) {
	(void)item;
	(void)source;
}
#endif

// Flatten enabled scene nodes into a temporary tree
static bool snapshot_node(struct wlr_scene_node *node, int lx, int ly,
	struct wlr_scene_tree *snapshot, struct sweets_snapshot_state *state) {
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
		struct sweets_snapshot_item *item =
			snapshot_item_create(state, SWEETS_SNAPSHOT_ITEM_RECT,
				&copy->node, lx, ly, rect->width, rect->height);
		if (item == NULL) {
			return false;
		}
		memcpy(item->base_color, rect->color, sizeof(item->base_color));
		snapshot_item_capture_shape(item, node);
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
		int width = copy->dst_width;
		int height = copy->dst_height;
		if (width <= 0 || height <= 0) {
			width = source->width;
			height = source->height;
			wlr_output_transform_coords(
				copy->transform, &width, &height);
		}
		struct sweets_snapshot_item *item =
			snapshot_item_create(state, SWEETS_SNAPSHOT_ITEM_BUFFER,
				&copy->node, lx, ly, width, height);
		if (item == NULL) {
			return false;
		}
		item->base_opacity = copy->opacity;
		item->source = copy->src_box;
		if (wlr_fbox_empty(&item->source)) {
			item->source = (struct wlr_fbox){
				.width = source->width,
				.height = source->height,
			};
		}
		pixman_region32_init(&item->opaque);
		pixman_region32_copy(&item->opaque, &copy->opaque_region);
		snapshot_item_capture_shape(item, node);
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
	struct sweets_snapshot_state *state = calloc(1, sizeof(*state));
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

struct sweets_snapshot_state *sweets_scene_snapshot_state(
	struct wlr_scene_tree *snapshot) {
	if (snapshot == NULL || snapshot->node.data == NULL) {
		return NULL;
	}
	struct sweets_snapshot_state *state = snapshot->node.data;
	return state->marker == &snapshot_marker ? state : NULL;
}

// Rects blend premultiplied, so every channel scales with the factor
void sweets_scene_snapshot_set_opacity(
	struct wlr_scene_tree *snapshot, float opacity) {
	struct sweets_snapshot_state *state =
		sweets_scene_snapshot_state(snapshot);
	if (state == NULL) {
		return;
	}
	if (opacity < 0.0f) {
		opacity = 0.0f;
	} else if (opacity > 1.0f) {
		opacity = 1.0f;
	}
	struct sweets_snapshot_item *item;
	wl_list_for_each (item, &state->items, link) {
		if (item->type == SWEETS_SNAPSHOT_ITEM_BUFFER) {
			wlr_scene_buffer_set_opacity(
				wlr_scene_buffer_from_node(item->node),
				item->base_opacity * opacity);
			continue;
		}
		float color[4];
		for (int i = 0; i < 4; i++) {
			color[i] = item->base_color[i] * opacity;
		}
		wlr_scene_rect_set_color(
			wlr_scene_rect_from_node(item->node), color);
	}
}
