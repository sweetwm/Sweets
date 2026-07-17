#include <assert.h>
#include <stdbool.h>
#include <stddef.h>

#include <wayland-server-core.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/xwayland.h>

#include "compositor/compositor.h"
#include "shell/view/view.h"
#include "shell/xwayland/view.h"
#include "shell/xwayland/view_internal.h"

static struct wlr_scene_tree *expected_parent;
static size_t scene_create_calls;

struct wlr_scene_tree *sweets_test_scene_tree_create(
	struct wlr_scene_tree *parent) {
	assert(parent == expected_parent);
	scene_create_calls++;
	return NULL;
}

static void unexpected_callback(void) {
	assert(false);
}

const struct sweets_view_impl sweets_xwayland_view_impl = {0};

void sweets_anim_open_forget(struct sweets_view *view) {
	unexpected_callback();
}

void sweets_resize_grab_abort(struct sweets_compositor *compositor) {
	unexpected_callback();
}

void sweets_grab_cancel_view(
	struct sweets_seat *seat, struct sweets_view *view) {
	unexpected_callback();
}

void sweets_view_slot_forget(
	struct sweets_compositor *compositor, struct sweets_view *gone) {
	unexpected_callback();
}

void sweets_txn_forget_view(struct sweets_view *view) {
	unexpected_callback();
}

void sweets_view_remove_saved_buffer(struct sweets_view *view) {
	unexpected_callback();
}

bool sweets_border_create(struct sweets_view *view) {
	unexpected_callback();
	return false;
}

void sweets_xwayland_view_associate(struct sweets_xwayland_view *xwl) {
	unexpected_callback();
}

void sweets_xwayland_view_map(struct sweets_xwayland_view *xwl) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_associate(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_dissociate(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_request_configure(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_request_activate(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_request_fullscreen(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_request_maximize(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_request_demands_attention(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_set_hints(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_set_decorations(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

void sweets_xwayland_view_handle_set_override_redirect(
	struct wl_listener *listener, void *data) {
	unexpected_callback();
}

static void init_signals(struct wlr_xwayland_surface *xsurface) {
	wl_signal_init(&xsurface->events.associate);
	wl_signal_init(&xsurface->events.dissociate);
	wl_signal_init(&xsurface->events.destroy);
	wl_signal_init(&xsurface->events.request_configure);
	wl_signal_init(&xsurface->events.request_activate);
	wl_signal_init(&xsurface->events.request_fullscreen);
	wl_signal_init(&xsurface->events.request_maximize);
	wl_signal_init(&xsurface->events.request_demands_attention);
	wl_signal_init(&xsurface->events.set_hints);
	wl_signal_init(&xsurface->events.set_decorations);
	wl_signal_init(&xsurface->events.set_override_redirect);
}

static void assert_no_listeners(const struct wlr_xwayland_surface *xsurface) {
	assert(wl_list_empty(&xsurface->events.associate.listener_list));
	assert(wl_list_empty(&xsurface->events.dissociate.listener_list));
	assert(wl_list_empty(&xsurface->events.destroy.listener_list));
	assert(wl_list_empty(
		&xsurface->events.request_configure.listener_list));
	assert(wl_list_empty(&xsurface->events.request_activate.listener_list));
	assert(wl_list_empty(
		&xsurface->events.request_fullscreen.listener_list));
	assert(wl_list_empty(&xsurface->events.request_maximize.listener_list));
	assert(wl_list_empty(
		&xsurface->events.request_demands_attention.listener_list));
	assert(wl_list_empty(&xsurface->events.set_hints.listener_list));
	assert(wl_list_empty(&xsurface->events.set_decorations.listener_list));
	assert(wl_list_empty(
		&xsurface->events.set_override_redirect.listener_list));
}

static void emit_post_failure_events(struct wlr_xwayland_surface *xsurface) {
	wl_signal_emit_mutable(&xsurface->events.associate, NULL);
	wl_signal_emit_mutable(&xsurface->events.request_configure, NULL);
	wl_signal_emit_mutable(&xsurface->events.request_activate, NULL);
	wl_signal_emit_mutable(&xsurface->events.request_fullscreen, NULL);
	wl_signal_emit_mutable(&xsurface->events.request_maximize, NULL);
	wl_signal_emit_mutable(
		&xsurface->events.request_demands_attention, NULL);
	wl_signal_emit_mutable(&xsurface->events.set_hints, NULL);
	wl_signal_emit_mutable(&xsurface->events.set_decorations, NULL);
	wl_signal_emit_mutable(&xsurface->events.set_override_redirect, NULL);
	wl_signal_emit_mutable(&xsurface->events.destroy, NULL);
}

int main(void) {
	struct wlr_scene_tree parent = {0};
	struct sweets_compositor compositor = {.normal_tree = &parent};
	struct wlr_xwayland_surface xsurface = {0};
	init_signals(&xsurface);
	expected_parent = &parent;

	sweets_xwayland_view_create(&compositor, &xsurface, false);

	assert(scene_create_calls == 1);
	assert(xsurface.data == NULL);
	assert_no_listeners(&xsurface);
	emit_post_failure_events(&xsurface);
	assert(xsurface.data == NULL);
	assert_no_listeners(&xsurface);
	return 0;
}
