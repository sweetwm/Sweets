#ifndef SWEETS_IPC_H
#define SWEETS_IPC_H

#include <limits.h>
#include <wayland-util.h>

struct sweets_compositor;
struct wl_event_source;

struct sweets_ipc {
	struct sweets_compositor *compositor;
	int fd; // listening socket, -1 if disabled
	struct wl_event_source *source;
	struct wl_list subscribers; // sweets_ipc_subscriber.link
	char path[PATH_MAX];
};

struct sweets_ipc *sweets_ipc_create(struct sweets_compositor *compositor);

void sweets_ipc_destroy(struct sweets_ipc *ipc);

char *sweets_ipc_dispatch(
	struct sweets_compositor *compositor, const char *request);

#endif
