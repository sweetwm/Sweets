#include <assert.h>
#include <stdlib.h>
#include <wlr/interfaces/wlr_buffer.h>
#include <wlr/types/wlr_buffer.h>
#include <wlr/types/wlr_scene.h>

#include "scene/snapshot.h"

static struct wlr_scene_rect *snapshot_rect(struct wlr_scene_tree *snapshot) {
	assert(!wl_list_empty(&snapshot->children));
	struct wlr_scene_node *node =
		wl_container_of(snapshot->children.next, node, link);
	return wlr_scene_rect_from_node(node);
}

struct test_buffer {
	struct wlr_buffer base;
};

static void test_buffer_destroy(struct wlr_buffer *buffer) {
	struct test_buffer *test = wl_container_of(buffer, test, base);
	wlr_buffer_finish(buffer);
	free(test);
}

static const struct wlr_buffer_impl test_buffer_impl = {
	.destroy = test_buffer_destroy,
};

static struct test_buffer *test_buffer_create(int width, int height) {
	struct test_buffer *buffer = calloc(1, sizeof(*buffer));
	assert(buffer != NULL);
	wlr_buffer_init(&buffer->base, &test_buffer_impl, width, height);
	return buffer;
}

static struct wlr_scene_buffer *snapshot_buffer(
	struct wlr_scene_tree *snapshot) {
	assert(!wl_list_empty(&snapshot->children));
	struct wlr_scene_node *node =
		wl_container_of(snapshot->children.next, node, link);
	return wlr_scene_buffer_from_node(node);
}

static void test_clip_and_restore(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	const float color[4] = {1.0f, 1.0f, 1.0f, 1.0f};
	struct wlr_scene_rect *source =
		wlr_scene_rect_create(&scene->tree, 100, 80, color);
	assert(source != NULL);
	wlr_scene_node_set_position(&source->node, 10, 20);

	struct wlr_scene_tree *snapshot =
		sweets_scene_snapshot(&source->node, &scene->tree);
	assert(snapshot != NULL);
	struct wlr_scene_rect *copy = snapshot_rect(snapshot);

	struct wlr_box clip = {.x = 30, .y = 25, .width = 40, .height = 30};
	sweets_scene_snapshot_set_clip(snapshot, &clip);
	assert(copy->node.enabled);
	assert(copy->node.x == 30 && copy->node.y == 25);
	assert(copy->width == 40 && copy->height == 30);

	clip = (struct wlr_box){.x = 200, .y = 200, .width = 10, .height = 10};
	sweets_scene_snapshot_set_clip(snapshot, &clip);
	assert(!copy->node.enabled);

	sweets_scene_snapshot_set_clip(snapshot, NULL);
	assert(copy->node.enabled);
	assert(copy->node.x == 10 && copy->node.y == 20);
	assert(copy->width == 100 && copy->height == 80);

	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_buffer_clip_preserves_pixels(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct test_buffer *buffer = test_buffer_create(100, 80);
	struct wlr_scene_buffer *source =
		wlr_scene_buffer_create(&scene->tree, &buffer->base);
	assert(source != NULL);
	wlr_scene_node_set_position(&source->node, 10, 20);

	struct wlr_scene_tree *snapshot =
		sweets_scene_snapshot(&source->node, &scene->tree);
	assert(snapshot != NULL);
	struct wlr_scene_buffer *copy = snapshot_buffer(snapshot);

	struct wlr_box clip = {.x = 30, .y = 25, .width = 40, .height = 30};
	sweets_scene_snapshot_set_clip(snapshot, &clip);
	assert(copy->node.x == 30 && copy->node.y == 25);
	assert(copy->dst_width == 40 && copy->dst_height == 30);
	assert(copy->src_box.x == 20.0 && copy->src_box.y == 5.0);
	assert(copy->src_box.width == 40.0 && copy->src_box.height == 30.0);

	sweets_scene_snapshot_set_clip(snapshot, NULL);
	assert(copy->node.x == 10 && copy->node.y == 20);
	assert(copy->dst_width == 100 && copy->dst_height == 80);
	assert(copy->src_box.x == 0.0 && copy->src_box.y == 0.0);
	assert(copy->src_box.width == 100.0 && copy->src_box.height == 80.0);

	wlr_buffer_drop(&buffer->base);
	wlr_scene_node_destroy(&scene->tree.node);
}

int main(void) {
	test_clip_and_restore();
	test_buffer_clip_preserves_pixels();
	return 0;
}
