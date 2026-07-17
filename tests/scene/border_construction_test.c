#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "scene/border.h"
#include "shell/view/view.h"

static struct wlr_scene_tree *expected_parent;
static struct wlr_scene_rect rects[4];
static size_t create_calls;
static size_t destroy_calls;
static size_t fail_at;

struct wlr_scene_rect *sweets_test_scene_rect_create(
	struct wlr_scene_tree *parent, int width, int height,
	const float color[static 4]) {
	assert(parent == expected_parent);
	assert(width == 0);
	assert(height == 0);
	assert(color != NULL);
	size_t call = create_calls++;
	return call == fail_at ? NULL : &rects[call];
}

void sweets_test_scene_node_destroy(struct wlr_scene_node *node) {
	assert(destroy_calls < create_calls);
	assert(node == &rects[destroy_calls].node);
	destroy_calls++;
}

bool sweets_layout_view_is_sole_tiled(struct sweets_view *view) {
	return false;
}

struct sweets_view *sweets_view_focused(struct sweets_compositor *compositor) {
	return NULL;
}

struct wlr_box sweets_view_geometry(struct sweets_view *view) {
	return (struct wlr_box){0};
}

static void reset(struct sweets_view *view,
	struct sweets_compositor *compositor, struct sweets_config *config,
	struct wlr_scene_tree *parent) {
	*view = (struct sweets_view){0};
	*compositor = (struct sweets_compositor){.config = config};
	*config = (struct sweets_config){0};
	*parent = (struct wlr_scene_tree){0};
	for (size_t i = 0; i < 4; i++) {
		rects[i] = (struct wlr_scene_rect){0};
	}
	view->compositor = compositor;
	view->scene_tree = parent;
	expected_parent = parent;
	create_calls = 0;
	destroy_calls = 0;
}

int main(void) {
	struct sweets_view view;
	struct sweets_compositor compositor;
	struct sweets_config config;
	struct wlr_scene_tree parent;

	for (fail_at = 0; fail_at < 4; fail_at++) {
		reset(&view, &compositor, &config, &parent);
		assert(!sweets_border_create(&view));
		assert(create_calls == fail_at + 1);
		assert(destroy_calls == fail_at);
		for (size_t i = 0; i < 4; i++) {
			assert(view.border[i] == NULL);
		}
	}

	reset(&view, &compositor, &config, &parent);
	fail_at = SIZE_MAX;
	assert(sweets_border_create(&view));
	assert(create_calls == 4);
	assert(destroy_calls == 0);
	for (size_t i = 0; i < 4; i++) {
		assert(view.border[i] == &rects[i]);
	}
	return 0;
}
