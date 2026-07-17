#include <limits.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wayland-client.h>

#include "buffer.h"
#include "client.h"
#include "ext-session-lock-v1-client-protocol.h"

struct lock_client;

struct lock_output {
	struct lock_client *client;
	struct lock_output *next;
	uint32_t registry_name;
	struct wl_output *output;
	struct wl_surface *surface;
	struct ext_session_lock_surface_v1 *lock_surface;
};

struct lock_client {
	struct wl_display *display;
	struct wl_registry *registry;
	struct wl_compositor *compositor;
	struct wl_shm *shm;
	struct ext_session_lock_manager_v1 *manager;
	struct ext_session_lock_v1 *lock;
	struct lock_output *outputs;
	struct lifecycle_buffer_store buffers;
	bool locked;
	bool finished;
	bool failed;
};

static volatile sig_atomic_t stop_requested;
static volatile sig_atomic_t unlock_requested;

static void handle_stop(int signal) {
	(void)signal;
	stop_requested = 1;
}

static void handle_unlock(int signal) {
	(void)signal;
	unlock_requested = 1;
}

static void lock_surface_configure(void *data,
	struct ext_session_lock_surface_v1 *lock_surface, uint32_t serial,
	uint32_t width, uint32_t height) {
	struct lock_output *output = data;
	ext_session_lock_surface_v1_ack_configure(lock_surface, serial);
	if (width > INT32_MAX || height > INT32_MAX ||
		!lifecycle_buffer_attach(&output->client->buffers,
			output->surface, (int32_t)width, (int32_t)height,
			0xff161622U)) {
		output->client->failed = true;
		return;
	}
	wl_surface_commit(output->surface);
}

static const struct ext_session_lock_surface_v1_listener lock_surface_listener =
	{
		.configure = lock_surface_configure,
};

static bool lock_output_create_surface(struct lock_output *output) {
	struct lock_client *client = output->client;
	if (client->lock == NULL || output->lock_surface != NULL) {
		return true;
	}
	output->surface = wl_compositor_create_surface(client->compositor);
	if (output->surface == NULL) {
		return false;
	}
	output->lock_surface = ext_session_lock_v1_get_lock_surface(
		client->lock, output->surface, output->output);
	if (output->lock_surface == NULL) {
		wl_surface_destroy(output->surface);
		output->surface = NULL;
		return false;
	}
	ext_session_lock_surface_v1_add_listener(
		output->lock_surface, &lock_surface_listener, output);
	return true;
}

static void lock_output_destroy(
	struct lock_client *client, struct lock_output *output) {
	struct lock_output **link = &client->outputs;
	while (*link != NULL && *link != output) {
		link = &(*link)->next;
	}
	if (*link == output) {
		*link = output->next;
	}
	if (output->lock_surface != NULL) {
		ext_session_lock_surface_v1_destroy(output->lock_surface);
	}
	if (output->surface != NULL) {
		wl_surface_destroy(output->surface);
	}
	if (output->output != NULL) {
		wl_output_destroy(output->output);
	}
	free(output);
}

static void lock_handle_locked(void *data, struct ext_session_lock_v1 *lock) {
	(void)lock;
	struct lock_client *client = data;
	client->locked = true;
	printf("locked\n");
	fflush(stdout);
}

static void lock_handle_finished(void *data, struct ext_session_lock_v1 *lock) {
	(void)lock;
	struct lock_client *client = data;
	client->finished = true;
	printf("finished\n");
	fflush(stdout);
}

static const struct ext_session_lock_v1_listener lock_listener = {
	.locked = lock_handle_locked,
	.finished = lock_handle_finished,
};

static void registry_global(void *data, struct wl_registry *registry,
	uint32_t name, const char *interface, uint32_t version) {
	struct lock_client *client = data;
	if (strcmp(interface, wl_compositor_interface.name) == 0) {
		uint32_t bind_version = version < 4 ? version : 4;
		client->compositor = wl_registry_bind(
			registry, name, &wl_compositor_interface, bind_version);
	} else if (strcmp(interface, wl_shm_interface.name) == 0) {
		client->shm =
			wl_registry_bind(registry, name, &wl_shm_interface, 1);
	} else if (strcmp(interface,
			   ext_session_lock_manager_v1_interface.name) == 0) {
		client->manager = wl_registry_bind(registry, name,
			&ext_session_lock_manager_v1_interface, 1);
	} else if (strcmp(interface, wl_output_interface.name) == 0) {
		struct lock_output *output = calloc(1, sizeof(*output));
		if (output == NULL) {
			client->failed = true;
			return;
		}
		output->client = client;
		output->registry_name = name;
		output->output = wl_registry_bind(
			registry, name, &wl_output_interface, 1);
		output->next = client->outputs;
		client->outputs = output;
		if (!lock_output_create_surface(output)) {
			client->failed = true;
		}
	}
}

static void registry_remove(
	void *data, struct wl_registry *registry, uint32_t name) {
	(void)registry;
	struct lock_client *client = data;
	struct lock_output *output = client->outputs;
	while (output != NULL) {
		if (output->registry_name == name) {
			lock_output_destroy(client, output);
			return;
		}
		output = output->next;
	}
}

static const struct wl_registry_listener registry_listener = {
	.global = registry_global,
	.global_remove = registry_remove,
};

static bool client_init(struct lock_client *client) {
	client->display = wl_display_connect(NULL);
	if (client->display == NULL) {
		return false;
	}
	client->registry = wl_display_get_registry(client->display);
	wl_registry_add_listener(client->registry, &registry_listener, client);
	if (wl_display_roundtrip(client->display) < 0 ||
		client->compositor == NULL || client->shm == NULL ||
		client->manager == NULL || client->outputs == NULL) {
		return false;
	}
	lifecycle_buffer_store_init(&client->buffers, client->shm);
	client->lock = ext_session_lock_manager_v1_lock(client->manager);
	if (client->lock == NULL) {
		return false;
	}
	ext_session_lock_v1_add_listener(client->lock, &lock_listener, client);
	for (struct lock_output *output = client->outputs; output != NULL;
		output = output->next) {
		if (!lock_output_create_surface(output)) {
			return false;
		}
	}
	return true;
}

static bool client_unlock(struct lock_client *client) {
	ext_session_lock_v1_unlock_and_destroy(client->lock);
	client->lock = NULL;
	if (wl_display_roundtrip(client->display) < 0) {
		return false;
	}
	printf("unlocked\n");
	fflush(stdout);
	return true;
}

static void client_finish(struct lock_client *client) {
	while (client->outputs != NULL) {
		lock_output_destroy(client, client->outputs);
	}
	lifecycle_buffer_store_finish(&client->buffers);
	if (client->lock != NULL) {
		if (client->locked) {
			wl_proxy_destroy((struct wl_proxy *)client->lock);
		} else {
			ext_session_lock_v1_destroy(client->lock);
		}
	}
	if (client->manager != NULL) {
		ext_session_lock_manager_v1_destroy(client->manager);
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

int main(void) {
	struct sigaction stop_action = {.sa_handler = handle_stop};
	sigemptyset(&stop_action.sa_mask);
	sigaction(SIGINT, &stop_action, NULL);
	sigaction(SIGTERM, &stop_action, NULL);
	struct sigaction unlock_action = {.sa_handler = handle_unlock};
	sigemptyset(&unlock_action.sa_mask);
	sigaction(SIGUSR1, &unlock_action, NULL);

	struct lock_client client = {0};
	if (!client_init(&client)) {
		fprintf(stderr, "failed to initialize lifecycle lock client\n");
		client_finish(&client);
		return EXIT_FAILURE;
	}
	while (!stop_requested && !client.finished && !client.failed) {
		if (unlock_requested && client.locked) {
			if (!client_unlock(&client)) {
				client.failed = true;
			}
			break;
		}
		if (!lifecycle_client_dispatch(client.display, 100)) {
			client.failed = true;
		}
	}
	client_finish(&client);
	return client.failed ? EXIT_FAILURE : EXIT_SUCCESS;
}
