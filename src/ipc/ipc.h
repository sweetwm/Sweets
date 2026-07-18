#ifndef SWEETS_IPC_H
#define SWEETS_IPC_H

#include <limits.h>
#include <stdbool.h>
#include <stddef.h>
#include <sys/types.h>
#include <wayland-util.h>

struct sweets_compositor;
struct wl_event_loop;
struct wl_event_source;

typedef char *(*sweets_ipc_dispatch_func)(void *data, const char *request);

struct sweets_ipc {
	struct sweets_compositor *compositor;
	struct wl_event_loop *event_loop;
	sweets_ipc_dispatch_func dispatch;
	void *dispatch_data;
	int fd; // listening socket, -1 if disabled
	struct wl_event_source *source;
	struct wl_list connections; // sweets_ipc_connection.link
	size_t connection_count;
	size_t connection_limit;
	int connection_timeout_ms;
	dev_t socket_device;
	ino_t socket_inode;
	uid_t owner_uid;
	bool socket_bound;
	char path[PATH_MAX];
};

struct sweets_ipc *sweets_ipc_create(struct sweets_compositor *compositor);

void sweets_ipc_destroy(struct sweets_ipc *ipc);

char *sweets_ipc_dispatch(
	struct sweets_compositor *compositor, const char *request);

#endif
