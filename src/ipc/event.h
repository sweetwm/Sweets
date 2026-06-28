#ifndef SWEETS_IPC_EVENT_H
#define SWEETS_IPC_EVENT_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_compositor;
struct sweets_ipc;

enum sweets_ipc_event {
	SWEETS_IPC_EVENT_FOCUS = 1 << 0,     // focused window changed
	SWEETS_IPC_EVENT_VIEW = 1 << 1,	     // window mapped/unmapped/minimized
	SWEETS_IPC_EVENT_WORKSPACE = 1 << 2, // active workspace changed
	SWEETS_IPC_EVENT_LAYOUT = 1 << 3,    // a workspace layout changed
	SWEETS_IPC_EVENT_TITLE = 1 << 4,     // a window's title changed
};

int sweets_ipc_event_parse_subscribe(const char *request, uint32_t *mask_out);

bool sweets_ipc_subscribe(struct sweets_ipc *ipc, int fd, uint32_t mask);

void sweets_ipc_emit(
	struct sweets_compositor *compositor, enum sweets_ipc_event event);

void sweets_ipc_subscribers_destroy(struct sweets_ipc *ipc);

#endif
