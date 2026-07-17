#include <assert.h>
#include <string.h>

#include "ipc/events/internal.h"
#include "ipc/transport/protocol.h"

static void test_single_event(void) {
	uint32_t mask = 0;
	assert(sweets_ipc_event_parse_subscribe("subscribe focus", &mask) == 1);
	assert(mask == SWEETS_IPC_EVENT_FOCUS);
}

static void test_multiple_events(void) {
	uint32_t mask = 0;
	assert(sweets_ipc_event_parse_subscribe(
		       "subscribe view workspace layout", &mask) == 1);
	assert(mask == (SWEETS_IPC_EVENT_VIEW | SWEETS_IPC_EVENT_WORKSPACE |
			       SWEETS_IPC_EVENT_LAYOUT));
}

static void test_all_expands(void) {
	uint32_t mask = 0;
	assert(sweets_ipc_event_parse_subscribe("subscribe all", &mask) == 1);
	assert(mask == sweets_ipc_event_all);
	// "all" must cover every named bit, including title
	assert((mask & SWEETS_IPC_EVENT_TITLE) != 0);
}

static void test_title_event(void) {
	uint32_t mask = 0;
	assert(sweets_ipc_event_parse_subscribe(
		       "subscribe focus title", &mask) == 1);
	assert(mask == (SWEETS_IPC_EVENT_FOCUS | SWEETS_IPC_EVENT_TITLE));
}

static void test_trailing_newline_and_tabs(void) {
	uint32_t mask = 0;
	assert(sweets_ipc_event_parse_subscribe(
		       "subscribe\tfocus\tview\n", &mask) == 1);
	assert(mask == (SWEETS_IPC_EVENT_FOCUS | SWEETS_IPC_EVENT_VIEW));
}

static void test_not_a_subscribe(void) {
	uint32_t mask = 0xABCD;
	// A non-subscribe line is not our concern
	assert(sweets_ipc_event_parse_subscribe("views", &mask) == 0);
	assert(sweets_ipc_event_parse_subscribe("", &mask) == 0);
	assert(mask == 0xABCD);
}

static void test_rejects_bad_subscribe(void) {
	uint32_t mask = 0;
	// Unknown event name rejects the whole request
	assert(sweets_ipc_event_parse_subscribe("subscribe bogus", &mask) ==
		-1);
	assert(sweets_ipc_event_parse_subscribe(
		       "subscribe focus bogus", &mask) == -1);
	// subscribe with no events is rejected
	assert(sweets_ipc_event_parse_subscribe("subscribe", &mask) == -1);
}

static void test_rejects_overlong_request(void) {
	char request[SWEETS_IPC_MAX_REQUEST_SIZE + 2];
	memset(request, 'x', sizeof(request) - 1);
	request[sizeof(request) - 1] = '\0';
	uint32_t mask = 0;
	assert(sweets_ipc_event_parse_subscribe(request, &mask) == -1);
}

static void test_labels_round_trip(void) {
	assert(sweets_ipc_event_label(SWEETS_IPC_EVENT_FOCUS)[0] == 'f');
	assert(sweets_ipc_event_label(SWEETS_IPC_EVENT_WORKSPACE)[0] == 'w');
}

int main(void) {
	test_single_event();
	test_multiple_events();
	test_all_expands();
	test_title_event();
	test_trailing_newline_and_tabs();
	test_not_a_subscribe();
	test_rejects_bad_subscribe();
	test_rejects_overlong_request();
	test_labels_round_trip();
	return 0;
}
