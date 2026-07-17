#include <assert.h>
#include <stdbool.h>
#include <stddef.h>

#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_session_lock_v1.h>

#include "session/lock_surface.h"

struct test_state {
	bool fail_scene;
	size_t scene_calls;
	size_t event_calls;
};

static struct test_state state;

static struct wlr_scene_tree *create_scene(
	struct wlr_scene_tree *parent, struct wlr_surface *surface) {
	state.scene_calls++;
	return state.fail_scene ? NULL : parent;
}

static void handle_event(struct wl_listener *listener, void *data) {
	state.event_calls++;
}

static void init_surface(struct wlr_session_lock_surface_v1 *lock_surface,
	struct wlr_surface *surface) {
	wl_signal_init(&lock_surface->events.destroy);
	wl_signal_init(&surface->events.map);
	lock_surface->surface = surface;
}

static void assert_unpublished(
	const struct sweets_lock_surface_attachment *attachment,
	const struct wlr_session_lock_surface_v1 *lock_surface) {
	assert(attachment->surface == NULL);
	assert(wl_list_empty(&lock_surface->events.destroy.listener_list));
	assert(wl_list_empty(&lock_surface->surface->events.map.listener_list));
}

static void test_scene_failure_does_not_publish(void) {
	struct wlr_scene_tree parent = {0};
	struct wlr_surface surface = {0};
	struct wlr_session_lock_surface_v1 lock_surface = {0};
	struct sweets_lock_surface_attachment attachment = {0};
	init_surface(&lock_surface, &surface);
	state = (struct test_state){.fail_scene = true};

	assert(!sweets_lock_surface_attach_with_create(&attachment, &parent,
		&lock_surface, handle_event, handle_event, create_scene));
	assert(state.scene_calls == 1);
	assert_unpublished(&attachment, &lock_surface);

	sweets_lock_surface_detach(&attachment);
	wl_signal_emit_mutable(&lock_surface.events.destroy, NULL);
	wl_signal_emit_mutable(&surface.events.map, NULL);
	assert(state.event_calls == 0);
	assert_unpublished(&attachment, &lock_surface);
}

static void test_success_publishes_and_detaches(void) {
	struct wlr_scene_tree parent = {0};
	struct wlr_surface surface = {0};
	struct wlr_session_lock_surface_v1 lock_surface = {0};
	struct sweets_lock_surface_attachment attachment = {0};
	init_surface(&lock_surface, &surface);
	state = (struct test_state){0};

	assert(sweets_lock_surface_attach_with_create(&attachment, &parent,
		&lock_surface, handle_event, handle_event, create_scene));
	assert(state.scene_calls == 1);
	assert(attachment.surface == &lock_surface);
	assert(!wl_list_empty(&lock_surface.events.destroy.listener_list));
	assert(!wl_list_empty(&surface.events.map.listener_list));

	sweets_lock_surface_detach(&attachment);
	assert_unpublished(&attachment, &lock_surface);
	wl_signal_emit_mutable(&lock_surface.events.destroy, NULL);
	wl_signal_emit_mutable(&surface.events.map, NULL);
	assert(state.event_calls == 0);
}

int main(void) {
	test_scene_failure_does_not_publish();
	test_success_publishes_and_detaches();
	return 0;
}
