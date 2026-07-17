#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wayland-client.h>

#include "buffer.h"
#include "client.h"
#include "xdg-shell-client-protocol.h"

struct xdg_client {
	struct wl_display *display;
	struct wl_registry *registry;
	struct wl_compositor *compositor;
	struct wl_shm *shm;
	struct xdg_wm_base *shell;
	struct wl_surface *surface;
	struct xdg_surface *xdg_surface;
	struct xdg_toplevel *toplevel;
	struct lifecycle_buffer_store buffers;
	int32_t width;
	int32_t height;
	bool failed;
	bool closed;
};

static volatile sig_atomic_t stop_requested;

static void handle_stop(int signal) {
	(void)signal;
	stop_requested = 1;
}

static void shell_ping(void *data, struct xdg_wm_base *shell, uint32_t serial) {
	(void)data;
	xdg_wm_base_pong(shell, serial);
}

static const struct xdg_wm_base_listener shell_listener = {
	.ping = shell_ping,
};

static void toplevel_configure(void *data, struct xdg_toplevel *toplevel,
	int32_t width, int32_t height, struct wl_array *states) {
	(void)toplevel;
	(void)states;
	struct xdg_client *client = data;
	if (width > 0 && height > 0) {
		client->width = width;
		client->height = height;
	}
}

static void toplevel_close(void *data, struct xdg_toplevel *toplevel) {
	(void)toplevel;
	struct xdg_client *client = data;
	client->closed = true;
}

static void toplevel_bounds(void *data, struct xdg_toplevel *toplevel,
	int32_t width, int32_t height) {
	(void)data;
	(void)toplevel;
	(void)width;
	(void)height;
}

static void toplevel_capabilities(void *data, struct xdg_toplevel *toplevel,
	struct wl_array *capabilities) {
	(void)data;
	(void)toplevel;
	(void)capabilities;
}

static const struct xdg_toplevel_listener toplevel_listener = {
	.configure = toplevel_configure,
	.close = toplevel_close,
	.configure_bounds = toplevel_bounds,
	.wm_capabilities = toplevel_capabilities,
};

static void surface_configure(
	void *data, struct xdg_surface *surface, uint32_t serial) {
	struct xdg_client *client = data;
	xdg_surface_ack_configure(surface, serial);
	int32_t width = client->width > 0 ? client->width : 640;
	int32_t height = client->height > 0 ? client->height : 480;
	xdg_surface_set_window_geometry(surface, 0, 0, width, height);
	if (!lifecycle_buffer_attach(&client->buffers, client->surface, width,
		    height, 0xff3f6f9fU)) {
		client->failed = true;
		return;
	}
	wl_surface_commit(client->surface);
}

static const struct xdg_surface_listener surface_listener = {
	.configure = surface_configure,
};

static void registry_global(void *data, struct wl_registry *registry,
	uint32_t name, const char *interface, uint32_t version) {
	struct xdg_client *client = data;
	if (strcmp(interface, wl_compositor_interface.name) == 0) {
		uint32_t bind_version = version < 4 ? version : 4;
		client->compositor = wl_registry_bind(
			registry, name, &wl_compositor_interface, bind_version);
	} else if (strcmp(interface, wl_shm_interface.name) == 0) {
		client->shm =
			wl_registry_bind(registry, name, &wl_shm_interface, 1);
	} else if (strcmp(interface, xdg_wm_base_interface.name) == 0) {
		client->shell = wl_registry_bind(
			registry, name, &xdg_wm_base_interface, 1);
	}
}

static void registry_remove(
	void *data, struct wl_registry *registry, uint32_t name) {
	(void)data;
	(void)registry;
	(void)name;
}

static const struct wl_registry_listener registry_listener = {
	.global = registry_global,
	.global_remove = registry_remove,
};

static bool client_init(
	struct xdg_client *client, const char *app_id, const char *title) {
	client->display = wl_display_connect(NULL);
	if (client->display == NULL) {
		return false;
	}
	client->registry = wl_display_get_registry(client->display);
	wl_registry_add_listener(client->registry, &registry_listener, client);
	if (wl_display_roundtrip(client->display) < 0 ||
		client->compositor == NULL || client->shm == NULL ||
		client->shell == NULL) {
		return false;
	}
	lifecycle_buffer_store_init(&client->buffers, client->shm);
	xdg_wm_base_add_listener(client->shell, &shell_listener, client);
	client->surface = wl_compositor_create_surface(client->compositor);
	if (client->surface == NULL) {
		return false;
	}
	client->xdg_surface =
		xdg_wm_base_get_xdg_surface(client->shell, client->surface);
	if (client->xdg_surface == NULL) {
		return false;
	}
	client->toplevel = xdg_surface_get_toplevel(client->xdg_surface);
	if (client->toplevel == NULL) {
		return false;
	}
	xdg_surface_add_listener(
		client->xdg_surface, &surface_listener, client);
	xdg_toplevel_add_listener(client->toplevel, &toplevel_listener, client);
	xdg_toplevel_set_app_id(client->toplevel, app_id);
	xdg_toplevel_set_title(client->toplevel, title);
	wl_surface_commit(client->surface);
	return true;
}

static void client_finish(struct xdg_client *client) {
	if (client->toplevel != NULL) {
		xdg_toplevel_destroy(client->toplevel);
	}
	if (client->xdg_surface != NULL) {
		xdg_surface_destroy(client->xdg_surface);
	}
	if (client->surface != NULL) {
		wl_surface_destroy(client->surface);
	}
	lifecycle_buffer_store_finish(&client->buffers);
	if (client->shell != NULL) {
		xdg_wm_base_destroy(client->shell);
	}
	if (client->shm != NULL) {
		wl_shm_destroy(client->shm);
	}
	if (client->compositor != NULL) {
		wl_compositor_destroy(client->compositor);
	}
	if (client->registry != NULL) {
		wl_registry_destroy(client->registry);
	}
	if (client->display != NULL) {
		wl_display_disconnect(client->display);
	}
}

int main(int argc, char **argv) {
	if (argc != 3) {
		fprintf(stderr, "usage: %s APP_ID TITLE\n", argv[0]);
		return EXIT_FAILURE;
	}
	struct sigaction action = {.sa_handler = handle_stop};
	sigemptyset(&action.sa_mask);
	sigaction(SIGINT, &action, NULL);
	sigaction(SIGTERM, &action, NULL);

	struct xdg_client client = {0};
	if (!client_init(&client, argv[1], argv[2])) {
		fprintf(stderr, "failed to initialize lifecycle XDG client\n");
		client_finish(&client);
		return EXIT_FAILURE;
	}
	while (!stop_requested && !client.closed && !client.failed) {
		if (!lifecycle_client_dispatch(client.display, 100)) {
			client.failed = true;
		}
	}
	client_finish(&client);
	return client.failed ? EXIT_FAILURE : EXIT_SUCCESS;
}
