#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <unistd.h>
#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "ipc/client/io.h"
#include "ipc/ipc.h"
#include "ipc/transport/connection.h"
#include "ipc/transport/protocol.h"
#include "util/fd.h"

struct test_dispatch {
	int calls;
	char request[SWEETS_IPC_MAX_REQUEST_SIZE + 1];
	size_t response_size;
};

struct fixture {
	struct wl_display *display;
	struct wl_event_loop *event_loop;
	struct sweets_ipc ipc;
	struct test_dispatch dispatch;
};

static char *test_dispatch(void *data, const char *request) {
	struct test_dispatch *dispatch = data;
	dispatch->calls++;
	size_t request_len = strlen(request);
	assert(request_len < sizeof(dispatch->request));
	memcpy(dispatch->request, request, request_len + 1);

	size_t response_size = dispatch->response_size;
	if (response_size == 0) {
		response_size = 3;
	}
	char *response = malloc(response_size + 1);
	assert(response != NULL);
	memset(response, 'R', response_size);
	response[response_size - 1] = '\n';
	response[response_size] = '\0';
	return response;
}

static void fixture_init(struct fixture *fixture) {
	memset(fixture, 0, sizeof(*fixture));
	fixture->display = wl_display_create();
	assert(fixture->display != NULL);
	fixture->event_loop = wl_display_get_event_loop(fixture->display);
	assert(fixture->event_loop != NULL);
	fixture->ipc.fd = -1;
	sweets_ipc_connections_init(&fixture->ipc, fixture->event_loop,
		test_dispatch, &fixture->dispatch);
}

static void fixture_finish(struct fixture *fixture) {
	sweets_ipc_connections_destroy(&fixture->ipc);
	assert(fixture->ipc.connection_count == 0);
	wl_display_destroy(fixture->display);
}

static int fixture_add_connection(struct fixture *fixture) {
	int pair[2];
	assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	assert(sweets_fd_set_cloexec_nonblock(pair[0]));
	assert(sweets_ipc_connection_create(&fixture->ipc, pair[0]));
	return pair[1];
}

static void dispatch_events(struct fixture *fixture, int timeout_ms) {
	assert(wl_event_loop_dispatch(fixture->event_loop, timeout_ms) >= 0);
}

static size_t read_available(int fd, char *buf, size_t cap) {
	size_t len = 0;
	while (len < cap) {
		ssize_t n = recv(fd, buf + len, cap - len, MSG_DONTWAIT);
		if (n > 0) {
			len += (size_t)n;
			continue;
		}
		if (n == 0) {
			break;
		}
		if (errno == EINTR) {
			continue;
		}
		assert(errno == EAGAIN || errno == EWOULDBLOCK);
		break;
	}
	return len;
}

static void expect_reply_contains(int fd, const char *needle) {
	char response[256] = {0};
	size_t len = read_available(fd, response, sizeof(response) - 1);
	assert(len > 0);
	assert(strstr(response, needle) != NULL);
}

static void test_every_fragment_boundary(void) {
	const char request[] = "views\n";
	for (size_t split = 0; split <= sizeof(request) - 1; split++) {
		struct fixture fixture;
		fixture_init(&fixture);
		int peer = fixture_add_connection(&fixture);

		if (split > 0) {
			assert(sweets_ipc_client_send_all(
				peer, request, split));
		}
		dispatch_events(&fixture, 0);
		assert(fixture.ipc.connection_count ==
			(split == sizeof(request) - 1 ? 0 : 1));
		assert(fixture.dispatch.calls ==
			(split == sizeof(request) - 1 ? 1 : 0));
		if (split < sizeof(request) - 1) {
			assert(sweets_ipc_client_send_all(peer, request + split,
				sizeof(request) - 1 - split));
			dispatch_events(&fixture, 0);
		}
		assert(fixture.dispatch.calls == 1);
		assert(strcmp(fixture.dispatch.request, "views") == 0);
		expect_reply_contains(peer, "RR\n");

		close(peer);
		fixture_finish(&fixture);
	}
}

static void test_bytewise_fragmentation(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	int peer = fixture_add_connection(&fixture);
	const char request[] = "output DP-1\n";
	for (size_t i = 0; i < sizeof(request) - 1; i++) {
		assert(write(peer, request + i, 1) == 1);
		dispatch_events(&fixture, 0);
		assert(fixture.dispatch.calls ==
			(i == sizeof(request) - 2 ? 1 : 0));
	}
	assert(strcmp(fixture.dispatch.request, "output DP-1") == 0);
	close(peer);
	fixture_finish(&fixture);
}

static void test_rejects_malformed_frames(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	int peer = fixture_add_connection(&fixture);
	const char nul_request[] = {'v', 'i', '\0', 'e', 'w', 's', '\n'};
	assert(sweets_ipc_client_send_all(
		peer, nul_request, sizeof(nul_request)));
	dispatch_events(&fixture, 0);
	assert(fixture.dispatch.calls == 0);
	expect_reply_contains(peer, "contains NUL");
	close(peer);
	fixture_finish(&fixture);

	fixture_init(&fixture);
	peer = fixture_add_connection(&fixture);
	assert(sweets_ipc_client_send_all(peer, "views\nquit\n", 11));
	dispatch_events(&fixture, 0);
	assert(fixture.dispatch.calls == 0);
	expect_reply_contains(peer, "one request per connection");
	close(peer);
	fixture_finish(&fixture);

	fixture_init(&fixture);
	peer = fixture_add_connection(&fixture);
	char *large = malloc(SWEETS_IPC_MAX_REQUEST_SIZE + 2);
	assert(large != NULL);
	memset(large, 'x', SWEETS_IPC_MAX_REQUEST_SIZE + 1);
	large[SWEETS_IPC_MAX_REQUEST_SIZE + 1] = '\n';
	assert(sweets_ipc_client_send_all(
		peer, large, SWEETS_IPC_MAX_REQUEST_SIZE + 2));
	free(large);
	dispatch_events(&fixture, 0);
	assert(fixture.dispatch.calls == 0);
	expect_reply_contains(peer, "request too long");
	close(peer);
	fixture_finish(&fixture);
}

static void test_rejects_incomplete_frame(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	int peer = fixture_add_connection(&fixture);
	assert(sweets_ipc_client_send_all(peer, "views", 5));
	assert(shutdown(peer, SHUT_WR) == 0);
	dispatch_events(&fixture, 0);
	assert(fixture.dispatch.calls == 0);
	expect_reply_contains(peer, "incomplete request");
	close(peer);
	fixture_finish(&fixture);
}

static void test_bounds_response_size(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	fixture.dispatch.response_size = SWEETS_IPC_MAX_RESPONSE_SIZE + 1;
	int peer = fixture_add_connection(&fixture);
	assert(sweets_ipc_client_send_all(peer, "views\n", 6));
	dispatch_events(&fixture, 0);
	assert(fixture.dispatch.calls == 1);
	expect_reply_contains(peer, "response too large");
	close(peer);
	fixture_finish(&fixture);
}

static void test_subscription_lifecycle(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	fixture.ipc.connection_timeout_ms = 1;
	int peer = fixture_add_connection(&fixture);
	assert(sweets_ipc_client_send_all(peer, "subscribe focus\n", 16));
	dispatch_events(&fixture, 0);
	expect_reply_contains(peer, "OK\n");
	assert(sweets_ipc_connections_event_wanted(
		&fixture.ipc, SWEETS_IPC_EVENT_FOCUS));
	assert(!sweets_ipc_connections_event_wanted(
		&fixture.ipc, SWEETS_IPC_EVENT_VIEW));

	dispatch_events(&fixture, 10);
	assert(fixture.ipc.connection_count == 1);
	sweets_ipc_connections_broadcast(
		&fixture.ipc, SWEETS_IPC_EVENT_FOCUS, "event focus\n", 12);
	expect_reply_contains(peer, "event focus\n");

	close(peer);
	dispatch_events(&fixture, 0);
	assert(fixture.ipc.connection_count == 0);
	fixture_finish(&fixture);
}

static void test_idle_timeout_and_connection_limit(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	fixture.ipc.connection_timeout_ms = 1;
	int peer = fixture_add_connection(&fixture);
	dispatch_events(&fixture, 10);
	assert(fixture.ipc.connection_count == 0);
	close(peer);
	fixture_finish(&fixture);

	fixture_init(&fixture);
	fixture.ipc.connection_limit = 1;
	peer = fixture_add_connection(&fixture);
	int pair[2];
	assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	assert(sweets_fd_set_cloexec_nonblock(pair[0]));
	assert(!sweets_ipc_connection_create(&fixture.ipc, pair[0]));
	expect_reply_contains(pair[1], "connection limit");
	assert(fixture.ipc.connection_count == 1);
	close(pair[1]);
	close(peer);
	fixture_finish(&fixture);
}

static void test_queued_output_teardown(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	fixture.dispatch.response_size = SWEETS_IPC_MAX_RESPONSE_SIZE;
	int peer = fixture_add_connection(&fixture);
	int send_buffer = 4096;
	assert(setsockopt(peer, SOL_SOCKET, SO_RCVBUF, &send_buffer,
		       sizeof(send_buffer)) == 0);
	assert(sweets_ipc_client_send_all(peer, "views\n", 6));
	dispatch_events(&fixture, 0);
	assert(fixture.dispatch.calls == 1);
	assert(fixture.ipc.connection_count == 1);
	sweets_ipc_connections_destroy(&fixture.ipc);
	assert(fixture.ipc.connection_count == 0);
	close(peer);
	fixture_finish(&fixture);
}

static void test_slow_response_times_out(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	fixture.ipc.connection_timeout_ms = 1;
	fixture.dispatch.response_size = SWEETS_IPC_MAX_RESPONSE_SIZE;
	int peer = fixture_add_connection(&fixture);
	int receive_buffer = 4096;
	assert(setsockopt(peer, SOL_SOCKET, SO_RCVBUF, &receive_buffer,
		       sizeof(receive_buffer)) == 0);
	assert(sweets_ipc_client_send_all(peer, "views\n", 6));
	dispatch_events(&fixture, 0);
	assert(fixture.ipc.connection_count == 1);
	dispatch_events(&fixture, 10);
	assert(fixture.ipc.connection_count == 0);
	close(peer);
	fixture_finish(&fixture);
}

static void test_slow_subscriber_is_dropped(void) {
	struct fixture fixture;
	fixture_init(&fixture);
	int peer = fixture_add_connection(&fixture);
	assert(sweets_ipc_client_send_all(peer, "subscribe all\n", 14));
	dispatch_events(&fixture, 0);
	expect_reply_contains(peer, "OK\n");

	char *event = malloc(64 * 1024);
	assert(event != NULL);
	memset(event, 'e', 64 * 1024);
	for (int i = 0; i < 64 && fixture.ipc.connection_count != 0; i++) {
		sweets_ipc_connections_broadcast(
			&fixture.ipc, SWEETS_IPC_EVENT_FOCUS, event, 64 * 1024);
	}
	free(event);
	assert(fixture.ipc.connection_count == 0);
	close(peer);
	fixture_finish(&fixture);
}

struct receive_job {
	int fd;
	size_t size;
	bool success;
};

static void *receive_repeated_bytes(void *data) {
	struct receive_job *job = data;
	size_t received = 0;
	char buf[4096];
	while (received < job->size) {
		ssize_t n = sweets_ipc_client_recv(job->fd, buf, sizeof(buf));
		if (n <= 0) {
			return NULL;
		}
		for (ssize_t i = 0; i < n; i++) {
			if (buf[i] != 's') {
				return NULL;
			}
		}
		received += (size_t)n;
	}
	job->success = true;
	return NULL;
}

static void test_client_send_all_handles_short_writes(void) {
	int pair[2];
	assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	int buffer_size = 1024;
	assert(setsockopt(pair[0], SOL_SOCKET, SO_SNDBUF, &buffer_size,
		       sizeof(buffer_size)) == 0);

	const size_t data_size = 1024 * 1024;
	char *data = malloc(data_size);
	assert(data != NULL);
	memset(data, 's', data_size);
	struct receive_job job = {
		.fd = pair[1],
		.size = data_size,
	};
	pthread_t reader;
	assert(pthread_create(&reader, NULL, receive_repeated_bytes, &job) ==
		0);
	assert(sweets_ipc_client_send_all(pair[0], data, data_size));
	assert(pthread_join(reader, NULL) == 0);
	assert(job.success);
	close(pair[0]);
	close(pair[1]);
	free(data);

	assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	close(pair[1]);
	assert(!sweets_ipc_client_send_all(pair[0], "x", 1));
	close(pair[0]);
}

int main(void) {
	test_every_fragment_boundary();
	test_bytewise_fragmentation();
	test_rejects_malformed_frames();
	test_rejects_incomplete_frame();
	test_bounds_response_size();
	test_subscription_lifecycle();
	test_idle_timeout_and_connection_limit();
	test_queued_output_teardown();
	test_slow_response_times_out();
	test_slow_subscriber_is_dropped();
	test_client_send_all_handles_short_writes();
	return 0;
}
