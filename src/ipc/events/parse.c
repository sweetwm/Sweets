#include "ipc/events/internal.h"

#include <stdbool.h>
#include <string.h>

#include "ipc/transport/protocol.h"

static const struct {
	const char *name;
	enum sweets_ipc_event bit;
} event_names[] = {
	{"focus", SWEETS_IPC_EVENT_FOCUS},
	{"view", SWEETS_IPC_EVENT_VIEW},
	{"workspace", SWEETS_IPC_EVENT_WORKSPACE},
	{"layout", SWEETS_IPC_EVENT_LAYOUT},
	{"title", SWEETS_IPC_EVENT_TITLE},
};

const uint32_t sweets_ipc_event_all =
	SWEETS_IPC_EVENT_FOCUS | SWEETS_IPC_EVENT_VIEW |
	SWEETS_IPC_EVENT_WORKSPACE | SWEETS_IPC_EVENT_LAYOUT |
	SWEETS_IPC_EVENT_TITLE;

const char *sweets_ipc_event_label(enum sweets_ipc_event event) {
	for (size_t i = 0; i < sizeof(event_names) / sizeof(event_names[0]);
		i++) {
		if (event_names[i].bit == event) {
			return event_names[i].name;
		}
	}
	return "unknown";
}

int sweets_ipc_event_parse_subscribe(const char *request, uint32_t *mask_out) {
	if (request == NULL) {
		return 0;
	}
	size_t request_len = strnlen(request, SWEETS_IPC_MAX_REQUEST_SIZE + 1);
	if (request_len > SWEETS_IPC_MAX_REQUEST_SIZE) {
		return -1;
	}
	char line[SWEETS_IPC_MAX_REQUEST_SIZE + 1];
	memcpy(line, request, request_len + 1);
	line[strcspn(line, "\r\n")] = '\0';

	char *save = NULL;
	const char *cmd = strtok_r(line, " \t", &save);
	if (cmd == NULL || strcmp(cmd, "subscribe") != 0) {
		return 0;
	}

	uint32_t mask = 0;
	const char *tok;
	while ((tok = strtok_r(NULL, " \t", &save)) != NULL) {
		if (strcmp(tok, "all") == 0) {
			mask = sweets_ipc_event_all;
			continue;
		}
		bool found = false;
		for (size_t i = 0;
			i < sizeof(event_names) / sizeof(event_names[0]); i++) {
			if (strcmp(tok, event_names[i].name) == 0) {
				mask |= event_names[i].bit;
				found = true;
				break;
			}
		}
		if (!found) {
			return -1; // unknown event name rejects the whole
				   // request
		}
	}
	if (mask == 0) {
		return -1; // subscribe must name at least one event
	}
	*mask_out = mask;
	return 1;
}
