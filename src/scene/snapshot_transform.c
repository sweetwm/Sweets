#include "scene/snapshot.h"

#include <math.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/transform.h>

#include "scene/snapshot_internal.h"

static bool intersect_box(const struct wlr_box *box, const struct wlr_box *clip,
	struct wlr_box *intersection) {
	return clip == NULL ? (*intersection = *box, true)
			    : wlr_box_intersection(intersection, box, clip);
}

static void set_buffer_item(struct sweets_snapshot_item *item,
	const struct wlr_box *box, const struct wlr_box *intersection,
	bool preserve_opaque) {
	struct wlr_scene_buffer *buffer =
		wlr_scene_buffer_from_node(item->node);
	int crop_x = intersection->x - box->x;
	int crop_y = intersection->y - box->y;
	struct wlr_fbox source = item->source;
	int buffer_width = buffer->buffer->width;
	int buffer_height = buffer->buffer->height;
	wlr_fbox_transform(&source, &source, buffer->transform, buffer_width,
		buffer_height);
	source.x += (double)crop_x * source.width / box->width;
	source.y += (double)crop_y * source.height / box->height;
	source.width *= (double)intersection->width / box->width;
	source.height *= (double)intersection->height / box->height;
	wlr_fbox_transform(&source, &source,
		wlr_output_transform_invert(buffer->transform), buffer_width,
		buffer_height);

	pixman_region32_t opaque;
	pixman_region32_init(&opaque);
	if (preserve_opaque) {
		pixman_region32_copy(&opaque, &item->opaque);
		pixman_region32_translate(&opaque, -crop_x, -crop_y);
		pixman_region32_intersect_rect(&opaque, &opaque, 0, 0,
			intersection->width, intersection->height);
	}
	wlr_scene_node_set_position(
		item->node, intersection->x, intersection->y);
	wlr_scene_buffer_set_source_box(buffer, &source);
	wlr_scene_buffer_set_dest_size(
		buffer, intersection->width, intersection->height);
	wlr_scene_buffer_set_opaque_region(buffer, &opaque);
	pixman_region32_fini(&opaque);
}

static void set_item_box(struct sweets_snapshot_item *item, struct wlr_box box,
	const struct wlr_box *clip, bool preserve_opaque) {
	struct wlr_box intersection;
	bool visible = box.width > 0 && box.height > 0 &&
		       intersect_box(&box, clip, &intersection);
	wlr_scene_node_set_enabled(item->node, visible);
	if (!visible) {
		return;
	}
	if (item->type == SWEETS_SNAPSHOT_ITEM_RECT) {
		struct wlr_scene_rect *rect =
			wlr_scene_rect_from_node(item->node);
		wlr_scene_node_set_position(
			item->node, intersection.x, intersection.y);
		wlr_scene_rect_set_size(
			rect, intersection.width, intersection.height);
		return;
	}
	set_buffer_item(item, &box, &intersection, preserve_opaque);
}

void sweets_scene_snapshot_set_clip(
	struct wlr_scene_tree *snapshot, const struct wlr_box *clip) {
	struct sweets_snapshot_state *state =
		sweets_scene_snapshot_state(snapshot);
	if (state == NULL) {
		return;
	}
	struct sweets_snapshot_item *item;
	wl_list_for_each (item, &state->items, link) {
		struct wlr_box box = {
			.x = item->x,
			.y = item->y,
			.width = item->width,
			.height = item->height,
		};
		set_item_box(item, box, clip, true);
	}
}

static int transform_edge(int value, int source_start, int source_size,
	int destination_start, int destination_size) {
	double relative = (double)(value - source_start) / source_size;
	return destination_start + (int)lround(relative * destination_size);
}

void sweets_scene_snapshot_set_box(struct wlr_scene_tree *snapshot,
	const struct wlr_box *source, const struct wlr_box *destination,
	const struct wlr_box *clip) {
	struct sweets_snapshot_state *state =
		sweets_scene_snapshot_state(snapshot);
	if (state == NULL || source == NULL || destination == NULL ||
		source->width <= 0 || source->height <= 0) {
		return;
	}
	struct sweets_snapshot_item *item;
	wl_list_for_each (item, &state->items, link) {
		int x1 = transform_edge(item->x, source->x, source->width,
			destination->x, destination->width);
		int y1 = transform_edge(item->y, source->y, source->height,
			destination->y, destination->height);
		int x2 = transform_edge(item->x + item->width, source->x,
			source->width, destination->x, destination->width);
		int y2 = transform_edge(item->y + item->height, source->y,
			source->height, destination->y, destination->height);
		set_item_box(item, (struct wlr_box){x1, y1, x2 - x1, y2 - y1},
			clip, false);
	}
}
