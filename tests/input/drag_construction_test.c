#include <assert.h>
#include <stdbool.h>

#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "input/input.h"

static struct wlr_scene_tree *expected_parent;
static struct wlr_scene_tree icons;
static bool fail_create;
static size_t create_calls;
static size_t enabled_calls;
static size_t destroy_calls;

struct wlr_scene_tree *sweets_test_scene_tree_create(
	struct wlr_scene_tree *parent) {
	assert(parent == expected_parent);
	create_calls++;
	return fail_create ? NULL : &icons;
}

void sweets_test_scene_node_set_enabled(
	struct wlr_scene_node *node, bool enabled) {
	assert(node == &icons.node);
	assert(!enabled);
	enabled_calls++;
}

void sweets_test_scene_node_destroy(struct wlr_scene_node *node) {
	assert(node == &icons.node);
	destroy_calls++;
}

void sweets_cursor_refresh_focus(struct sweets_seat *seat) {
	assert(false);
}

void sweets_seat_focus_surface(
	struct sweets_seat *seat, struct wlr_surface *surface) {
	assert(false);
}

static void init(struct sweets_seat *seat, struct sweets_compositor *compositor,
	struct wlr_scene *scene, struct wlr_seat *wlr_seat) {
	*seat = (struct sweets_seat){0};
	*compositor = (struct sweets_compositor){.scene = scene};
	*scene = (struct wlr_scene){0};
	*wlr_seat = (struct wlr_seat){0};
	icons = (struct wlr_scene_tree){0};
	wl_signal_init(&wlr_seat->events.request_start_drag);
	wl_signal_init(&wlr_seat->events.start_drag);
	seat->compositor = compositor;
	seat->wlr_seat = wlr_seat;
	expected_parent = &scene->tree;
	create_calls = 0;
	enabled_calls = 0;
	destroy_calls = 0;
}

int main(void) {
	struct sweets_seat seat;
	struct sweets_compositor compositor;
	struct wlr_scene scene;
	struct wlr_seat wlr_seat;

	init(&seat, &compositor, &scene, &wlr_seat);
	fail_create = true;
	assert(!sweets_drag_init(&seat));
	assert(create_calls == 1);
	assert(enabled_calls == 0);
	assert(seat.drag.icons == NULL);
	assert(wl_list_empty(
		&wlr_seat.events.request_start_drag.listener_list));
	assert(wl_list_empty(&wlr_seat.events.start_drag.listener_list));
	sweets_drag_finish(&seat);
	assert(destroy_calls == 0);

	init(&seat, &compositor, &scene, &wlr_seat);
	fail_create = false;
	assert(sweets_drag_init(&seat));
	assert(create_calls == 1);
	assert(enabled_calls == 1);
	assert(!wl_list_empty(
		&wlr_seat.events.request_start_drag.listener_list));
	assert(!wl_list_empty(&wlr_seat.events.start_drag.listener_list));
	sweets_drag_finish(&seat);
	assert(seat.drag.icons == NULL);
	assert(wl_list_empty(
		&wlr_seat.events.request_start_drag.listener_list));
	assert(wl_list_empty(&wlr_seat.events.start_drag.listener_list));
	assert(destroy_calls == 1);
	return 0;
}
