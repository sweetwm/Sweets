#include <assert.h>
#include <stdbool.h>

#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>

#include "compositor/compositor.h"
#include "scene/border.h"
#include "shell/view/view.h"
#include "shell/xdg/construction.h"

enum failure_stage {
	FAIL_SCENE,
	FAIL_SURFACE,
	FAIL_BORDER,
	FAIL_FOREIGN,
};

static enum failure_stage failure;
static struct wlr_scene_tree outer_tree;
static struct wlr_scene_tree surface_tree;
static size_t destroy_calls;
static size_t border_calls;
static size_t foreign_calls;
static size_t created_calls;

struct wlr_scene_tree *sweets_test_scene_tree_create(
	struct wlr_scene_tree *parent) {
	return failure == FAIL_SCENE ? NULL : &outer_tree;
}

struct wlr_scene_tree *sweets_test_scene_xdg_surface_create(
	struct wlr_scene_tree *parent, struct wlr_xdg_surface *xdg_surface) {
	assert(parent == &outer_tree);
	return failure == FAIL_SURFACE ? NULL : &surface_tree;
}

void sweets_test_scene_node_set_enabled(
	struct wlr_scene_node *node, bool enabled) {
	assert(node == &outer_tree.node);
	assert(!enabled);
}

void sweets_test_scene_node_destroy(struct wlr_scene_node *node) {
	assert(node == &outer_tree.node);
	destroy_calls++;
}

bool sweets_border_create(struct sweets_view *view) {
	assert(view->scene_tree == &outer_tree);
	assert(view->surface_tree == &surface_tree);
	border_calls++;
	return failure != FAIL_BORDER;
}

bool sweets_foreign_toplevel_create(struct sweets_view *view) {
	foreign_calls++;
	return failure != FAIL_FOREIGN;
}

static void created(struct sweets_view *view) {
	assert(view != NULL);
	created_calls++;
}

static void notify(struct wl_listener *listener, void *data) {
	assert(false);
}

static void init_signals(struct wlr_xdg_toplevel *toplevel,
	struct wlr_xdg_surface *base, struct wlr_surface *surface) {
	wl_signal_init(&surface->events.map);
	wl_signal_init(&surface->events.unmap);
	wl_signal_init(&surface->events.commit);
	wl_signal_init(&toplevel->events.destroy);
	wl_signal_init(&toplevel->events.request_move);
	wl_signal_init(&toplevel->events.request_resize);
	wl_signal_init(&toplevel->events.request_fullscreen);
	wl_signal_init(&base->events.new_popup);
}

static void assert_no_listeners(struct wlr_xdg_toplevel *toplevel,
	struct wlr_xdg_surface *base, struct wlr_surface *surface) {
	assert(wl_list_empty(&surface->events.map.listener_list));
	assert(wl_list_empty(&surface->events.unmap.listener_list));
	assert(wl_list_empty(&surface->events.commit.listener_list));
	assert(wl_list_empty(&toplevel->events.destroy.listener_list));
	assert(wl_list_empty(&toplevel->events.request_move.listener_list));
	assert(wl_list_empty(&toplevel->events.request_resize.listener_list));
	assert(wl_list_empty(
		&toplevel->events.request_fullscreen.listener_list));
	assert(wl_list_empty(&base->events.new_popup.listener_list));
}

int main(void) {
	const struct sweets_view_impl impl = {0};
	const struct sweets_xdg_view_events events = {
		.created = created,
		.map = notify,
		.unmap = notify,
		.commit = notify,
		.destroy = notify,
		.new_popup = notify,
		.request_move = notify,
		.request_resize = notify,
		.request_fullscreen = notify,
	};

	for (failure = FAIL_SCENE; failure <= FAIL_FOREIGN; failure++) {
		struct wlr_scene_tree parent = {0};
		struct sweets_compositor compositor = {.normal_tree = &parent};
		struct wlr_surface surface = {0};
		struct wlr_xdg_surface base = {.surface = &surface};
		struct wlr_xdg_toplevel toplevel = {.base = &base};
		outer_tree = (struct wlr_scene_tree){0};
		surface_tree = (struct wlr_scene_tree){0};
		destroy_calls = 0;
		border_calls = 0;
		foreign_calls = 0;
		created_calls = 0;
		init_signals(&toplevel, &base, &surface);

		assert(!sweets_xdg_view_construct(
			&compositor, &toplevel, &impl, &events));
		assert(base.data == NULL);
		assert(created_calls == 1);
		assert(destroy_calls == (failure == FAIL_SCENE ? 0 : 1));
		assert(border_calls == (failure >= FAIL_BORDER ? 1 : 0));
		assert(foreign_calls == (failure >= FAIL_FOREIGN ? 1 : 0));
		assert_no_listeners(&toplevel, &base, &surface);
	}
	return 0;
}
