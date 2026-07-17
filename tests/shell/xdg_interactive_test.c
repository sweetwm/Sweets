#include <assert.h>
#include <linux/input-event-codes.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <wayland-client.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/edges.h>

#include "shell/xdg/interactive.h"
#include "xdg-shell-client-protocol.h"

struct server_state {
	struct wl_display *display;
	struct wlr_seat *seat;
	struct wlr_xdg_toplevel *toplevel;
	bool request_seen;
	bool request_authorized;
	struct wl_listener new_toplevel;
	struct wl_listener commit;
	struct wl_listener destroy;
	struct wl_listener request_move;
	struct wl_listener request_resize;
};

struct client_state {
	struct wl_display *display;
	struct wl_registry *registry;
	struct wl_compositor *compositor;
	struct wl_subcompositor *subcompositor;
	struct wl_seat *seat;
	struct wl_pointer *pointer;
	struct xdg_wm_base *xdg_shell;
	struct wl_surface *surface;
	struct wl_surface *other_surface;
	struct wl_surface *child_surface;
	struct wl_subsurface *subsurface;
	struct xdg_surface *xdg_surface;
	struct xdg_toplevel *toplevel;
	uint32_t button_serial;
};

struct roundtrip_state {
	struct wl_display *display;
	int result;
	atomic_bool done;
};

static void *run_roundtrip(void *data) {
	struct roundtrip_state *state = data;
	state->result = wl_display_roundtrip(state->display);
	atomic_store_explicit(&state->done, true, memory_order_release);
	return NULL;
}

static void pump_roundtrip(
	struct server_state *server, struct client_state *client) {
	struct roundtrip_state state = {
		.display = client->display, .result = -1, .done = false};
	pthread_t thread;
	assert(pthread_create(&thread, NULL, run_roundtrip, &state) == 0);
	struct wl_event_loop *loop = wl_display_get_event_loop(server->display);
	for (int attempts = 0;
		attempts < 100 &&
		!atomic_load_explicit(&state.done, memory_order_acquire);
		attempts++) {
		assert(wl_event_loop_dispatch(loop, 10) >= 0);
		wl_display_flush_clients(server->display);
	}
	assert(atomic_load_explicit(&state.done, memory_order_acquire));
	assert(pthread_join(thread, NULL) == 0);
	assert(state.result >= 0);
}

static void server_handle_commit(struct wl_listener *listener, void *data) {
	struct server_state *server = wl_container_of(listener, server, commit);
	(void)data;
	if (server->toplevel->base->initial_commit) {
		wlr_xdg_surface_schedule_configure(server->toplevel->base);
	}
}

static void server_handle_move(struct wl_listener *listener, void *data) {
	struct server_state *server =
		wl_container_of(listener, server, request_move);
	struct wlr_xdg_toplevel_move_event *event = data;
	server->request_seen = true;
	server->request_authorized =
		event->toplevel == server->toplevel &&
		sweets_xdg_interactive_request_valid(server->seat, event->seat,
			server->toplevel->base->surface, event->serial);
}

static void server_handle_resize(struct wl_listener *listener, void *data) {
	struct server_state *server =
		wl_container_of(listener, server, request_resize);
	struct wlr_xdg_toplevel_resize_event *event = data;
	server->request_seen = true;
	server->request_authorized =
		event->toplevel == server->toplevel &&
		sweets_xdg_resize_edges_valid(event->edges) &&
		sweets_xdg_interactive_request_valid(server->seat, event->seat,
			server->toplevel->base->surface, event->serial);
}

static void server_handle_toplevel_destroy(
	struct wl_listener *listener, void *data) {
	struct server_state *server =
		wl_container_of(listener, server, destroy);
	(void)data;
	wl_list_remove(&server->commit.link);
	wl_list_remove(&server->destroy.link);
	wl_list_remove(&server->request_move.link);
	wl_list_remove(&server->request_resize.link);
	server->toplevel = NULL;
}

static void server_handle_new_toplevel(
	struct wl_listener *listener, void *data) {
	struct server_state *server =
		wl_container_of(listener, server, new_toplevel);
	assert(server->toplevel == NULL);
	server->toplevel = data;

	server->commit.notify = server_handle_commit;
	wl_signal_add(&server->toplevel->base->surface->events.commit,
		&server->commit);
	server->destroy.notify = server_handle_toplevel_destroy;
	wl_signal_add(&server->toplevel->events.destroy, &server->destroy);
	server->request_move.notify = server_handle_move;
	wl_signal_add(
		&server->toplevel->events.request_move, &server->request_move);
	server->request_resize.notify = server_handle_resize;
	wl_signal_add(&server->toplevel->events.request_resize,
		&server->request_resize);
}

static void pointer_enter(void *data, struct wl_pointer *pointer,
	uint32_t serial, struct wl_surface *surface, wl_fixed_t sx,
	wl_fixed_t sy) {
}

static void pointer_leave(void *data, struct wl_pointer *pointer,
	uint32_t serial, struct wl_surface *surface) {
}

static void pointer_motion(void *data, struct wl_pointer *pointer,
	uint32_t time, wl_fixed_t sx, wl_fixed_t sy) {
}

static void pointer_button(void *data, struct wl_pointer *pointer,
	uint32_t serial, uint32_t time, uint32_t button, uint32_t state) {
	struct client_state *client = data;
	if (state == WL_POINTER_BUTTON_STATE_PRESSED) {
		client->button_serial = serial;
	}
}

static void pointer_axis(void *data, struct wl_pointer *pointer, uint32_t time,
	uint32_t axis, wl_fixed_t value) {
}

static const struct wl_pointer_listener pointer_listener = {
	.enter = pointer_enter,
	.leave = pointer_leave,
	.motion = pointer_motion,
	.button = pointer_button,
	.axis = pointer_axis,
};

static void seat_capabilities(
	void *data, struct wl_seat *seat, uint32_t capabilities) {
}

static void seat_name(void *data, struct wl_seat *seat, const char *name) {
}

static const struct wl_seat_listener seat_listener = {
	.capabilities = seat_capabilities,
	.name = seat_name,
};

static void xdg_ping(
	void *data, struct xdg_wm_base *xdg_shell, uint32_t serial) {
	xdg_wm_base_pong(xdg_shell, serial);
}

static const struct xdg_wm_base_listener xdg_shell_listener = {
	.ping = xdg_ping,
};

static void xdg_surface_configure(
	void *data, struct xdg_surface *surface, uint32_t serial) {
	xdg_surface_ack_configure(surface, serial);
}

static const struct xdg_surface_listener xdg_surface_listener = {
	.configure = xdg_surface_configure,
};

static void toplevel_configure(void *data, struct xdg_toplevel *toplevel,
	int32_t width, int32_t height, struct wl_array *states) {
}

static void toplevel_close(void *data, struct xdg_toplevel *toplevel) {
}

static void toplevel_configure_bounds(void *data, struct xdg_toplevel *toplevel,
	int32_t width, int32_t height) {
}

static void toplevel_wm_capabilities(void *data, struct xdg_toplevel *toplevel,
	struct wl_array *capabilities) {
}

static const struct xdg_toplevel_listener toplevel_listener = {
	.configure = toplevel_configure,
	.close = toplevel_close,
	.configure_bounds = toplevel_configure_bounds,
	.wm_capabilities = toplevel_wm_capabilities,
};

static void registry_global(void *data, struct wl_registry *registry,
	uint32_t name, const char *interface, uint32_t version) {
	struct client_state *client = data;
	if (strcmp(interface, wl_compositor_interface.name) == 0) {
		client->compositor = wl_registry_bind(registry, name,
			&wl_compositor_interface, version < 6 ? version : 6);
	} else if (strcmp(interface, wl_subcompositor_interface.name) == 0) {
		client->subcompositor = wl_registry_bind(
			registry, name, &wl_subcompositor_interface, 1);
	} else if (strcmp(interface, wl_seat_interface.name) == 0) {
		client->seat =
			wl_registry_bind(registry, name, &wl_seat_interface, 1);
		wl_seat_add_listener(client->seat, &seat_listener, client);
	} else if (strcmp(interface, xdg_wm_base_interface.name) == 0) {
		client->xdg_shell = wl_registry_bind(registry, name,
			&xdg_wm_base_interface, version < 6 ? version : 6);
	}
}

static void registry_remove(
	void *data, struct wl_registry *registry, uint32_t name) {
}

static const struct wl_registry_listener registry_listener = {
	.global = registry_global,
	.global_remove = registry_remove,
};

static void create_client_objects(
	struct server_state *server, struct client_state *client) {
	client->registry = wl_display_get_registry(client->display);
	wl_registry_add_listener(client->registry, &registry_listener, client);
	pump_roundtrip(server, client);
	assert(client->compositor != NULL);
	assert(client->subcompositor != NULL);
	assert(client->seat != NULL);
	assert(client->xdg_shell != NULL);
	xdg_wm_base_add_listener(
		client->xdg_shell, &xdg_shell_listener, client);

	client->pointer = wl_seat_get_pointer(client->seat);
	wl_pointer_add_listener(client->pointer, &pointer_listener, client);
	client->surface = wl_compositor_create_surface(client->compositor);
	client->other_surface =
		wl_compositor_create_surface(client->compositor);
	client->child_surface =
		wl_compositor_create_surface(client->compositor);
	client->subsurface = wl_subcompositor_get_subsurface(
		client->subcompositor, client->child_surface, client->surface);
	client->xdg_surface =
		xdg_wm_base_get_xdg_surface(client->xdg_shell, client->surface);
	xdg_surface_add_listener(
		client->xdg_surface, &xdg_surface_listener, client);
	client->toplevel = xdg_surface_get_toplevel(client->xdg_surface);
	xdg_toplevel_add_listener(client->toplevel, &toplevel_listener, client);
	wl_surface_commit(client->surface);

	pump_roundtrip(server, client);
	pump_roundtrip(server, client);
	pump_roundtrip(server, client);
	assert(server->toplevel != NULL);
	assert(server->toplevel->base->configured);
}

static struct wlr_surface *server_surface(
	struct server_state *server, struct wl_surface *surface) {
	uint32_t id = wl_proxy_get_id((struct wl_proxy *)surface);
	struct wl_resource *resource = wl_client_get_object(
		server->toplevel->base->client->client, id);
	assert(resource != NULL);
	return wlr_surface_from_resource(resource);
}

static uint32_t press_surface(struct server_state *server,
	struct client_state *client, struct wlr_surface *surface,
	uint32_t button) {
	wlr_seat_pointer_notify_enter(server->seat, surface, 1.0, 1.0);
	client->button_serial = 0;
	uint32_t serial = wlr_seat_pointer_notify_button(
		server->seat, 10, button, WL_POINTER_BUTTON_STATE_PRESSED);
	assert(serial != 0);
	pump_roundtrip(server, client);
	assert(client->button_serial == serial);
	return serial;
}

static void release_button(struct server_state *server, uint32_t button) {
	wlr_seat_pointer_notify_button(
		server->seat, 11, button, WL_POINTER_BUTTON_STATE_RELEASED);
}

static void expect_move(struct server_state *server,
	struct client_state *client, uint32_t serial, bool authorized) {
	server->request_seen = false;
	server->request_authorized = false;
	xdg_toplevel_move(client->toplevel, client->seat, serial);
	pump_roundtrip(server, client);
	assert(server->request_seen);
	assert(server->request_authorized == authorized);
}

static void expect_resize(struct server_state *server,
	struct client_state *client, uint32_t serial, uint32_t edges,
	bool authorized) {
	server->request_seen = false;
	server->request_authorized = false;
	xdg_toplevel_resize(client->toplevel, client->seat, serial, edges);
	pump_roundtrip(server, client);
	assert(server->request_seen);
	assert(server->request_authorized == authorized);
}

static void test_requests(
	struct server_state *server, struct client_state *client) {
	struct wlr_surface *surface = server_surface(server, client->surface);
	struct wlr_surface *other =
		server_surface(server, client->other_surface);
	struct wlr_surface *child =
		server_surface(server, client->child_surface);

	expect_move(server, client, 1, false);

	uint32_t serial = press_surface(server, client, surface, BTN_LEFT);
	release_button(server, BTN_LEFT);
	expect_move(server, client, serial, false);

	serial = press_surface(server, client, other, BTN_LEFT);
	expect_move(server, client, serial, false);
	release_button(server, BTN_LEFT);

	serial = press_surface(server, client, surface, BTN_LEFT);
	expect_move(server, client, serial + 1, false);
	expect_move(server, client, serial, true);
	release_button(server, BTN_LEFT);

	serial = press_surface(server, client, child, BTN_LEFT);
	expect_move(server, client, serial, true);
	release_button(server, BTN_LEFT);

	serial = press_surface(server, client, surface, BTN_LEFT);
	press_surface(server, client, surface, BTN_RIGHT);
	expect_move(server, client, serial, false);
	release_button(server, BTN_RIGHT);
	release_button(server, BTN_LEFT);

	serial = press_surface(server, client, surface, BTN_LEFT);
	expect_resize(
		server, client, serial, XDG_TOPLEVEL_RESIZE_EDGE_NONE, false);
	expect_resize(server, client, serial, XDG_TOPLEVEL_RESIZE_EDGE_TOP_LEFT,
		true);

	struct wlr_seat_client other_client = {.seat = server->seat};
	assert(!sweets_xdg_interactive_request_valid(
		server->seat, &other_client, surface, serial));
	struct wlr_seat other_seat = {0};
	other_client.seat = &other_seat;
	assert(!sweets_xdg_interactive_request_valid(
		server->seat, &other_client, surface, serial));
	release_button(server, BTN_LEFT);
}

static void test_resize_edges(void) {
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_TOP));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_BOTTOM));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_LEFT));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_RIGHT));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_TOP | WLR_EDGE_LEFT));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_TOP | WLR_EDGE_RIGHT));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_BOTTOM | WLR_EDGE_LEFT));
	assert(sweets_xdg_resize_edges_valid(WLR_EDGE_BOTTOM | WLR_EDGE_RIGHT));
	assert(!sweets_xdg_resize_edges_valid(WLR_EDGE_NONE));
	assert(!sweets_xdg_resize_edges_valid(WLR_EDGE_TOP | WLR_EDGE_BOTTOM));
	assert(!sweets_xdg_resize_edges_valid(WLR_EDGE_LEFT | WLR_EDGE_RIGHT));
	assert(!sweets_xdg_resize_edges_valid(1U << 31));
}

static void destroy_client_objects(
	struct server_state *server, struct client_state *client) {
	xdg_toplevel_destroy(client->toplevel);
	xdg_surface_destroy(client->xdg_surface);
	wl_subsurface_destroy(client->subsurface);
	wl_surface_destroy(client->child_surface);
	wl_surface_destroy(client->other_surface);
	wl_surface_destroy(client->surface);
	wl_pointer_destroy(client->pointer);
	wl_seat_destroy(client->seat);
	xdg_wm_base_destroy(client->xdg_shell);
	wl_subcompositor_destroy(client->subcompositor);
	wl_compositor_destroy(client->compositor);
	wl_registry_destroy(client->registry);
	pump_roundtrip(server, client);
	assert(server->toplevel == NULL);
}

int main(void) {
	struct server_state server = {0};
	struct client_state client = {0};
	server.display = wl_display_create();
	assert(server.display != NULL);
	assert(wlr_compositor_create(server.display, 6, NULL) != NULL);
	assert(wlr_subcompositor_create(server.display) != NULL);
	server.seat = wlr_seat_create(server.display, "seat0");
	assert(server.seat != NULL);
	wlr_seat_set_capabilities(server.seat, WL_SEAT_CAPABILITY_POINTER);
	struct wlr_xdg_shell *xdg_shell =
		wlr_xdg_shell_create(server.display, 6);
	assert(xdg_shell != NULL);
	server.new_toplevel.notify = server_handle_new_toplevel;
	wl_signal_add(&xdg_shell->events.new_toplevel, &server.new_toplevel);

	int sockets[2];
	assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, sockets) ==
		0);
	assert(wl_client_create(server.display, sockets[0]) != NULL);
	client.display = wl_display_connect_to_fd(sockets[1]);
	assert(client.display != NULL);

	create_client_objects(&server, &client);
	test_requests(&server, &client);
	test_resize_edges();
	destroy_client_objects(&server, &client);

	wl_display_disconnect(client.display);
	wl_display_destroy_clients(server.display);
	wl_list_remove(&server.new_toplevel.link);
	wl_display_destroy(server.display);
	return 0;
}
