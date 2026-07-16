#include <assert.h>
#include <stdbool.h>
#include <stdlib.h>
#include <wlr/interfaces/wlr_buffer.h>
#include <wlr/types/wlr_buffer.h>
#include <wlr/types/wlr_scene.h>

#include "scene/snapshot.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/view.h"

static struct wlr_box mock_geometry;

struct wlr_box sweets_view_geometry(struct sweets_view *view) {
	(void)view;
	return mock_geometry;
}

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

static void test_clip_keeps_border_inside_output(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	const float focused[4] = {1.0f, 0.0f, 0.0f, 1.0f};
	struct wlr_scene_rect *source =
		wlr_scene_rect_create(&scene->tree, 60, 3, focused);
	assert(source != NULL);
	wlr_scene_node_set_position(&source->node, 90, 20);

	struct wlr_scene_tree *snapshot =
		sweets_scene_snapshot(&source->node, &scene->tree);
	assert(snapshot != NULL);
	struct wlr_scene_rect *copy = snapshot_rect(snapshot);

	struct wlr_box output = {.x = 0, .y = 0, .width = 100, .height = 80};
	sweets_scene_snapshot_set_clip(snapshot, &output);
	assert(copy->node.enabled);
	assert(copy->node.x == 90 && copy->node.y == 20);
	assert(copy->width == 10 && copy->height == 3);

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

static void test_box_scales_and_clips_buffer(void) {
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
	struct wlr_box source_box = {10, 20, 100, 80};
	struct wlr_box destination = {20, 30, 50, 40};
	struct wlr_box clip = {30, 35, 20, 10};
	sweets_scene_snapshot_set_box(
		snapshot, &source_box, &destination, &clip);

	assert(copy->node.x == 30 && copy->node.y == 35);
	assert(copy->dst_width == 20 && copy->dst_height == 10);
	assert(copy->src_box.x == 20.0 && copy->src_box.y == 10.0);
	assert(copy->src_box.width == 40.0 && copy->src_box.height == 20.0);
	assert(!pixman_region32_not_empty(&copy->opaque_region));

	wlr_buffer_drop(&buffer->base);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_box_scales_rect_from_center(void) {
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

	struct wlr_box source_box = {10, 20, 100, 80};
	struct wlr_box destination = {20, 30, 50, 40};
	sweets_scene_snapshot_set_box(
		snapshot, &source_box, &destination, NULL);
	assert(copy->node.x == 20 && copy->node.y == 30);
	assert(copy->width == 50 && copy->height == 40);

	wlr_scene_node_destroy(&scene->tree.node);
}

static bool color_close(float have, float want) {
	float diff = have - want;
	return diff > -0.001f && diff < 0.001f;
}

// Fade must scale every rect channel (premultiplied) and buffer opacity
static void test_opacity_scales_buffer_and_rect(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct wlr_scene_tree *source = wlr_scene_tree_create(&scene->tree);
	assert(source != NULL);
	const float color[4] = {0.8f, 0.4f, 0.2f, 1.0f};
	assert(wlr_scene_rect_create(source, 10, 10, color) != NULL);
	struct test_buffer *buffer = test_buffer_create(100, 80);
	struct wlr_scene_buffer *scene_buffer =
		wlr_scene_buffer_create(source, &buffer->base);
	assert(scene_buffer != NULL);
	wlr_scene_buffer_set_opacity(scene_buffer, 0.9f);

	struct wlr_scene_tree *snapshot =
		sweets_scene_snapshot(&source->node, &scene->tree);
	assert(snapshot != NULL);
	struct wlr_scene_rect *rect_copy = NULL;
	struct wlr_scene_buffer *buffer_copy = NULL;
	struct wlr_scene_node *node;
	wl_list_for_each (node, &snapshot->children, link) {
		if (node->type == WLR_SCENE_NODE_RECT) {
			rect_copy = wlr_scene_rect_from_node(node);
		} else if (node->type == WLR_SCENE_NODE_BUFFER) {
			buffer_copy = wlr_scene_buffer_from_node(node);
		}
	}
	assert(rect_copy != NULL && buffer_copy != NULL);

	sweets_scene_snapshot_set_opacity(snapshot, 0.5f);
	assert(color_close(rect_copy->color[0], 0.4f));
	assert(color_close(rect_copy->color[1], 0.2f));
	assert(color_close(rect_copy->color[2], 0.1f));
	assert(color_close(rect_copy->color[3], 0.5f));
	assert(color_close(buffer_copy->opacity, 0.45f));

	sweets_scene_snapshot_set_opacity(snapshot, 1.0f);
	assert(color_close(rect_copy->color[0], 0.8f));
	assert(color_close(rect_copy->color[3], 1.0f));
	assert(color_close(buffer_copy->opacity, 0.9f));

	wlr_buffer_drop(&buffer->base);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_saved_buffer_accounts_for_border_origin(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {0};
	view.scene_tree = wlr_scene_tree_create(&scene->tree);
	view.surface_tree = wlr_scene_tree_create(view.scene_tree);
	assert(view.scene_tree != NULL && view.surface_tree != NULL);
	wlr_scene_node_set_position(&view.surface_tree->node, 3, 3);
	const float color[4] = {1.0f, 1.0f, 1.0f, 1.0f};
	assert(wlr_scene_rect_create(view.surface_tree, 100, 80, color) !=
		NULL);
	mock_geometry = (struct wlr_box){.width = 100, .height = 80};

	assert(sweets_view_save_buffer(&view));
	sweets_view_clip_saved_buffer(&view, 40, 30);
	struct wlr_scene_rect *copy = snapshot_rect(view.saved_buffer);
	assert(copy->node.x == 3 && copy->node.y == 3);
	assert(copy->width == 40 && copy->height == 30);
	sweets_view_remove_saved_buffer(&view);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_saved_buffer_crops_xdg_geometry_once(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {0};
	view.scene_tree = wlr_scene_tree_create(&scene->tree);
	view.surface_tree = wlr_scene_tree_create(view.scene_tree);
	assert(view.scene_tree != NULL && view.surface_tree != NULL);
	wlr_scene_node_set_position(&view.surface_tree->node, 3, 3);
	struct test_buffer *buffer = test_buffer_create(120, 100);
	struct wlr_scene_buffer *root =
		wlr_scene_buffer_create(view.surface_tree, &buffer->base);
	assert(root != NULL);
	wlr_scene_node_set_position(&root->node, -10, -10);
	mock_geometry =
		(struct wlr_box){.x = 10, .y = 10, .width = 100, .height = 80};

	assert(sweets_view_save_buffer(&view));
	sweets_view_clip_saved_buffer(&view, 100, 80);
	struct wlr_scene_buffer *copy = snapshot_buffer(view.saved_buffer);
	assert(copy->node.x == 3 && copy->node.y == 3);
	assert(copy->dst_width == 100 && copy->dst_height == 80);
	assert(copy->src_box.x == 10.0 && copy->src_box.y == 10.0);
	assert(copy->src_box.width == 100.0 && copy->src_box.height == 80.0);
	sweets_view_remove_saved_buffer(&view);
	wlr_buffer_drop(&buffer->base);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_saved_buffer_tracks_border_change(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {0};
	view.scene_tree = wlr_scene_tree_create(&scene->tree);
	view.surface_tree = wlr_scene_tree_create(view.scene_tree);
	assert(view.scene_tree != NULL && view.surface_tree != NULL);
	const float color[4] = {1.0f, 1.0f, 1.0f, 1.0f};
	assert(wlr_scene_rect_create(view.surface_tree, 100, 80, color) !=
		NULL);
	mock_geometry = (struct wlr_box){.width = 100, .height = 80};

	assert(sweets_view_save_buffer(&view));
	wlr_scene_node_set_position(&view.surface_tree->node, 3, 3);
	sweets_view_clip_saved_buffer(&view, 40, 30);
	struct wlr_scene_rect *copy = snapshot_rect(view.saved_buffer);
	assert(view.saved_buffer->node.x == 3 &&
		view.saved_buffer->node.y == 3);
	assert(copy->node.x == 0 && copy->node.y == 0);
	assert(copy->width == 40 && copy->height == 30);
	sweets_view_remove_saved_buffer(&view);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_saved_buffer_scales_to_mode_target(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {0};
	view.scene_tree = wlr_scene_tree_create(&scene->tree);
	view.surface_tree = wlr_scene_tree_create(view.scene_tree);
	assert(view.scene_tree != NULL && view.surface_tree != NULL);
	wlr_scene_node_set_position(&view.surface_tree->node, 2, 2);
	const float color[4] = {1.0f, 1.0f, 1.0f, 1.0f};
	assert(wlr_scene_rect_create(view.surface_tree, 100, 80, color) !=
		NULL);
	mock_geometry = (struct wlr_box){.width = 100, .height = 80};

	assert(sweets_view_save_buffer(&view));
	wlr_scene_node_set_position(&view.surface_tree->node, 0, 0);
	sweets_view_scale_saved_buffer(&view, 104, 84);
	struct wlr_scene_rect *copy = snapshot_rect(view.saved_buffer);
	assert(view.saved_buffer->node.x == -2 &&
		view.saved_buffer->node.y == -2);
	assert(copy->node.x == 2 && copy->node.y == 2);
	assert(copy->width == 104 && copy->height == 84);
	sweets_view_remove_saved_buffer(&view);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_hidden_saved_buffer_captures_disabled_surface(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {0};
	view.scene_tree = wlr_scene_tree_create(&scene->tree);
	view.surface_tree = wlr_scene_tree_create(view.scene_tree);
	assert(view.scene_tree != NULL && view.surface_tree != NULL);
	const float color[4] = {1.0f, 1.0f, 1.0f, 1.0f};
	assert(wlr_scene_rect_create(view.surface_tree, 100, 80, color) !=
		NULL);
	wlr_scene_node_set_enabled(&view.scene_tree->node, false);
	wlr_scene_node_set_enabled(&view.surface_tree->node, false);
	mock_geometry = (struct wlr_box){.width = 100, .height = 80};

	assert(sweets_view_save_hidden_buffer(&view));
	assert(snapshot_rect(view.saved_buffer) != NULL);
	assert(!view.surface_tree->node.enabled);
	sweets_view_remove_saved_buffer(&view);
	wlr_scene_node_destroy(&scene->tree.node);
}

int main(void) {
	test_clip_and_restore();
	test_clip_keeps_border_inside_output();
	test_buffer_clip_preserves_pixels();
	test_box_scales_and_clips_buffer();
	test_box_scales_rect_from_center();
	test_opacity_scales_buffer_and_rect();
	test_saved_buffer_accounts_for_border_origin();
	test_saved_buffer_crops_xdg_geometry_once();
	test_saved_buffer_tracks_border_change();
	test_saved_buffer_scales_to_mode_target();
	test_hidden_saved_buffer_captures_disabled_surface();
	return 0;
}
