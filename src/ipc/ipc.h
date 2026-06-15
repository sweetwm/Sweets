#ifndef SWEETS_IPC_H
#define SWEETS_IPC_H

#include <limits.h>

struct sweets_compositor;
struct wl_event_source;

// Control socket for state queries and commands; one connection per request
struct sweets_ipc {
	struct sweets_compositor *compositor;
	int fd; // listening socket, -1 if disabled
	struct wl_event_source *source;
	char path[PATH_MAX];
};

// Create the IPC socket and register it on the event loop
struct sweets_ipc *sweets_ipc_create(struct sweets_compositor *compositor);

// Remove the event source, close the socket, and unlink the path.
void sweets_ipc_destroy(struct sweets_ipc *ipc);

// Execute one request line; returns an allocated "OK"/"ERR <msg>" response
// (caller frees)
char *sweets_ipc_dispatch(
	struct sweets_compositor *compositor, const char *request);

#endif
