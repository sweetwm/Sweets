#include "ipc/event.h"

#include <stdio.h>

#include "compositor/compositor.h"
#include "ipc/events/internal.h"
#include "ipc/ipc.h"
#include "ipc/transport/connection.h"

void sweets_ipc_broadcast(struct sweets_compositor *compositor,
	enum sweets_ipc_event event, const char *line, size_t len) {
	if (compositor->ipc == NULL) {
		return;
	}
	sweets_ipc_connections_broadcast(compositor->ipc, event, line, len);
}

bool sweets_ipc_event_wanted(
	struct sweets_compositor *compositor, enum sweets_ipc_event event) {
	return compositor->ipc != NULL &&
	       sweets_ipc_connections_event_wanted(compositor->ipc, event);
}

void sweets_ipc_emit(
	struct sweets_compositor *compositor, enum sweets_ipc_event event) {
	char line[64];
	int len = snprintf(line, sizeof(line), "event %s\n",
		sweets_ipc_event_label(event));
	if (len <= 0 || (size_t)len >= sizeof(line)) {
		return;
	}
	sweets_ipc_broadcast(compositor, event, line, (size_t)len);
}
