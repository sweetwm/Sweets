#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "compositor/scene_stack.h"

static struct wlr_scene *expected_scene;
static struct wlr_scene_tree trees[10];
static size_t create_calls;
static size_t fail_at;
static size_t special_calls;
static bool fail_special;
static size_t enabled_calls;

struct wlr_scene_tree *sweets_test_scene_tree_create(
	struct wlr_scene_tree *parent) {
	assert(parent == &expected_scene->tree);
	size_t call = create_calls++;
	return call == fail_at ? NULL : &trees[call];
}

void sweets_test_scene_node_set_enabled(
	struct wlr_scene_node *node, bool enabled) {
	assert(node == &trees[9].node);
	assert(!enabled);
	enabled_calls++;
}

bool sweets_special_workspace_init(struct sweets_compositor *compositor) {
	special_calls++;
	return !fail_special;
}

static void reset(
	struct sweets_compositor *compositor, struct wlr_scene *scene) {
	*compositor = (struct sweets_compositor){.scene = scene};
	*scene = (struct wlr_scene){0};
	for (size_t i = 0; i < 10; i++) {
		trees[i] = (struct wlr_scene_tree){0};
	}
	expected_scene = scene;
	create_calls = 0;
	special_calls = 0;
	fail_special = false;
	enabled_calls = 0;
}

int main(void) {
	struct sweets_compositor compositor;
	struct wlr_scene scene;

	for (fail_at = 0; fail_at < 10; fail_at++) {
		reset(&compositor, &scene);
		assert(!sweets_scene_stack_init(&compositor));
		assert(create_calls == fail_at + 1);
		assert(special_calls == (fail_at >= 5 ? 1 : 0));
		assert(enabled_calls == 0);
	}

	reset(&compositor, &scene);
	fail_at = SIZE_MAX;
	fail_special = true;
	assert(!sweets_scene_stack_init(&compositor));
	assert(create_calls == 5);
	assert(special_calls == 1);
	assert(enabled_calls == 0);

	reset(&compositor, &scene);
	fail_at = SIZE_MAX;
	assert(sweets_scene_stack_init(&compositor));
	assert(create_calls == 10);
	assert(special_calls == 1);
	assert(enabled_calls == 1);
	assert(compositor.session_lock_tree == &trees[9]);
	return 0;
}
