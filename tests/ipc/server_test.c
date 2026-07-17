#include <assert.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "ipc/ipc.h"

char *sweets_ipc_dispatch(
	struct sweets_compositor *compositor, const char *request) {
	(void)compositor;
	(void)request;
	char *response = malloc(4);
	assert(response != NULL);
	memcpy(response, "OK\n", 4);
	return response;
}

static char *copy_env(const char *name) {
	const char *value = getenv(name);
	if (value == NULL) {
		return NULL;
	}
	size_t len = strlen(value) + 1;
	char *copy = malloc(len);
	assert(copy != NULL);
	memcpy(copy, value, len);
	return copy;
}

static void restore_env(const char *name, char *value) {
	if (value != NULL) {
		assert(setenv(name, value, 1) == 0);
	} else {
		assert(unsetenv(name) == 0);
	}
	free(value);
}

static int connect_client(const char *path) {
	int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	assert(fd >= 0);
	struct sockaddr_un addr = {0};
	addr.sun_family = AF_UNIX;
	size_t path_len = strlen(path);
	assert(path_len < sizeof(addr.sun_path));
	memcpy(addr.sun_path, path, path_len + 1);
	assert(connect(fd, (struct sockaddr *)&addr, sizeof(addr)) == 0);
	return fd;
}

static void test_accept_cap_and_destroy(void) {
	char runtime[] = "/tmp/sweets-ipc-test-XXXXXX";
	assert(mkdtemp(runtime) != NULL);
	char *old_runtime = copy_env("XDG_RUNTIME_DIR");
	char *old_socket = copy_env("SWEETS_SOCKET");
	assert(setenv("XDG_RUNTIME_DIR", runtime, 1) == 0);

	struct sweets_compositor compositor = {0};
	compositor.wl_display = wl_display_create();
	assert(compositor.wl_display != NULL);
	compositor.event_loop =
		wl_display_get_event_loop(compositor.wl_display);
	compositor.socket = "h02-test";

	struct sweets_ipc *ipc = sweets_ipc_create(&compositor);
	assert(ipc != NULL);
	compositor.ipc = ipc;
	ipc->connection_limit = 2;
	char socket_path[sizeof(ipc->path)];
	memcpy(socket_path, ipc->path, sizeof(socket_path));

	int clients[3];
	for (size_t i = 0; i < 3; i++) {
		clients[i] = connect_client(ipc->path);
	}
	assert(wl_event_loop_dispatch(compositor.event_loop, 0) >= 0);
	assert(ipc->connection_count == 2);

	char response[64] = {0};
	ssize_t n = recv(clients[2], response, sizeof(response) - 1, 0);
	assert(n > 0);
	assert(strstr(response, "connection limit") != NULL);

	sweets_ipc_destroy(ipc);
	compositor.ipc = NULL;
	for (size_t i = 0; i < 2; i++) {
		char byte;
		assert(recv(clients[i], &byte, 1, 0) == 0);
	}
	for (size_t i = 0; i < 3; i++) {
		close(clients[i]);
	}
	assert(access(socket_path, F_OK) < 0 && errno == ENOENT);
	wl_display_destroy(compositor.wl_display);

	restore_env("SWEETS_SOCKET", old_socket);
	restore_env("XDG_RUNTIME_DIR", old_runtime);
	assert(rmdir(runtime) == 0);
}

int main(void) {
	test_accept_cap_and_destroy();
	return 0;
}
