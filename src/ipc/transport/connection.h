#ifndef SWEETS_IPC_TRANSPORT_CONNECTION_H
#define SWEETS_IPC_TRANSPORT_CONNECTION_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "ipc/event.h"
#include "ipc/ipc.h"

void sweets_ipc_connections_init(struct sweets_ipc *ipc,
	struct wl_event_loop *event_loop, sweets_ipc_dispatch_func dispatch,
	void *dispatch_data);

// Takes ownership of fd whether creation succeeds or fails
bool sweets_ipc_connection_create(struct sweets_ipc *ipc, int fd);
void sweets_ipc_connections_destroy(struct sweets_ipc *ipc);

void sweets_ipc_connections_broadcast(struct sweets_ipc *ipc,
	enum sweets_ipc_event event, const char *line, size_t len);
bool sweets_ipc_connections_event_wanted(
	struct sweets_ipc *ipc, enum sweets_ipc_event event);

#endif
