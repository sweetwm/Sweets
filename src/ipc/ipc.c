#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "sweets/ipc.h"
#include "sweets/ipc_socket.h"
#include "sweets/server.h"

#define SWEETS_IPC_MAX_REQUEST 4096

// One in-flight request connection. Single-shot: read a request, write the
// response, then tear down
struct ipc_client {
	struct sweets_ipc *ipc;
	int fd;
	struct wl_event_source *source;
};

static void set_cloexec_nonblock(int fd) {
	int fl = fcntl(fd, F_GETFL, 0);
	if (fl >= 0) {
		fcntl(fd, F_SETFL, fl | O_NONBLOCK);
	}
	int fd_fl = fcntl(fd, F_GETFD, 0);
	if (fd_fl >= 0) {
		fcntl(fd, F_SETFD, fd_fl | FD_CLOEXEC);
	}
}

static void client_destroy(struct ipc_client *client) {
	wl_event_source_remove(client->source);
	close(client->fd);
	free(client);
}

static void send_all(int fd, const char *data, size_t len) {
	size_t off = 0;
	while (off < len) {
		ssize_t written = send(fd, data + off, len - off, 0);
		if (written <= 0) {
			break;
		}
		off += (size_t)written;
	}
}

static int handle_client(int fd, uint32_t mask, void *data) {
	struct ipc_client *client = data;
	if (mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) {
		client_destroy(client);
		return 0;
	}

	char request[SWEETS_IPC_MAX_REQUEST];
	ssize_t n = recv(fd, request, sizeof(request) - 1, 0);
	if (n <= 0) {
		client_destroy(client);
		return 0;
	}
	request[n] = '\0';

	char *response = sweets_ipc_dispatch(client->ipc->server, request);
	if (response != NULL) {
		send_all(fd, response, strlen(response));
		free(response);
	}
	client_destroy(client);
	return 0;
}

static int handle_accept(int fd, uint32_t mask, void *data) {
	struct sweets_ipc *ipc = data;
	int client_fd = accept(fd, NULL, NULL);
	if (client_fd < 0) {
		return 0;
	}
	set_cloexec_nonblock(client_fd);

	struct ipc_client *client = calloc(1, sizeof(*client));
	if (client == NULL) {
		close(client_fd);
		return 0;
	}
	client->ipc = ipc;
	client->fd = client_fd;
	struct wl_event_loop *loop =
		wl_display_get_event_loop(ipc->server->wl_display);
	client->source = wl_event_loop_add_fd(
		loop, client_fd, WL_EVENT_READABLE, handle_client, client);
	if (client->source == NULL) {
		close(client_fd);
		free(client);
	}
	return 0;
}

struct sweets_ipc *sweets_ipc_create(struct sweets_server *server) {
	struct sweets_ipc *ipc = calloc(1, sizeof(*ipc));
	if (ipc == NULL) {
		return NULL;
	}
	ipc->server = server;
	ipc->fd = -1;

	if (!sweets_ipc_socket_path(
		    ipc->path, sizeof(ipc->path), server->socket)) {
		wlr_log(WLR_ERROR, "could not resolve IPC socket path");
		free(ipc);
		return NULL;
	}

	int fd = socket(AF_UNIX, SOCK_STREAM, 0);
	if (fd < 0) {
		wlr_log(WLR_ERROR, "IPC socket() failed");
		free(ipc);
		return NULL;
	}
	set_cloexec_nonblock(fd);

	struct sockaddr_un addr = {0};
	addr.sun_family = AF_UNIX;
	size_t path_len = strlen(ipc->path);
	if (path_len >= sizeof(addr.sun_path)) {
		wlr_log(WLR_ERROR, "IPC socket path too long: %s", ipc->path);
		close(fd);
		free(ipc);
		return NULL;
	}
	memcpy(addr.sun_path, ipc->path, path_len + 1);

	unlink(ipc->path); // clear a stale socket from a previous run
	if (bind(fd, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
		wlr_log(WLR_ERROR, "IPC bind failed for %s", ipc->path);
		close(fd);
		free(ipc);
		return NULL;
	}
	if (listen(fd, 16) < 0) {
		wlr_log(WLR_ERROR, "IPC listen failed");
		close(fd);
		unlink(ipc->path);
		free(ipc);
		return NULL;
	}

	struct wl_event_loop *loop =
		wl_display_get_event_loop(server->wl_display);
	ipc->source = wl_event_loop_add_fd(
		loop, fd, WL_EVENT_READABLE, handle_accept, ipc);
	if (ipc->source == NULL) {
		close(fd);
		unlink(ipc->path);
		free(ipc);
		return NULL;
	}

	ipc->fd = fd;
	setenv("SWEETS_SOCKET", ipc->path, true);
	wlr_log(WLR_INFO, "IPC listening on %s", ipc->path);
	return ipc;
}

void sweets_ipc_destroy(struct sweets_ipc *ipc) {
	if (ipc == NULL) {
		return;
	}
	if (ipc->source != NULL) {
		wl_event_source_remove(ipc->source);
	}
	if (ipc->fd >= 0) {
		close(ipc->fd);
	}
	unlink(ipc->path);
	free(ipc);
}
