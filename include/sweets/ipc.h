#ifndef SWEETS_IPC_H
#define SWEETS_IPC_H

#include <limits.h>

struct sweets_server;
struct wl_event_source;

// Control socket for querying state and dispatching commands. One short-lived
// connection per request; the listening fd lives on the compositor event loop
struct sweets_ipc {
	struct sweets_server *server;
	int fd; // listening socket, -1 if disabled
	struct wl_event_source *source;
	char path[PATH_MAX];
};

// Create the IPC socket for the running display and register it on the event
// loop
struct sweets_ipc *sweets_ipc_create(struct sweets_server *server);

// Remove the event source, close the socket, and unlink the path.
void sweets_ipc_destroy(struct sweets_ipc *ipc);

// Execute one validated request line and return a newly allocated response
// (caller frees). Responses start with "OK" or "ERR <message>"
char *sweets_ipc_dispatch(struct sweets_server *server, const char *request);

#endif
