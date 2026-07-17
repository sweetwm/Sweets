#define _GNU_SOURCE // NOLINT(bugprone-reserved-identifier)

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "ipc/ipc.h"
#include "ipc/transport/connection.h"
#include "ipc/transport/protocol.h"
#include "ipc/transport/socket_path.h"
#include "util/fd.h"

static char *dispatch_request(void *data, const char *request) {
	return sweets_ipc_dispatch(data, request);
}

static int create_listener_socket(void) {
	int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
	if (fd >= 0 || errno != EINVAL) {
		return fd;
	}

	fd = socket(AF_UNIX, SOCK_STREAM, 0);
	if (fd < 0) {
		return -1;
	}
	if (!sweets_fd_set_cloexec_nonblock(fd)) {
		int saved_errno = errno;
		close(fd);
		errno = saved_errno;
		return -1;
	}
	return fd;
}

static int accept_client(int listener_fd) {
	int fd = accept4(listener_fd, NULL, NULL, SOCK_NONBLOCK | SOCK_CLOEXEC);
	if (fd >= 0 || (errno != ENOSYS && errno != EINVAL)) {
		return fd;
	}

	fd = accept(listener_fd, NULL, NULL);
	if (fd < 0) {
		return -1;
	}
	if (!sweets_fd_set_cloexec_nonblock(fd)) {
		int saved_errno = errno;
		close(fd);
		errno = saved_errno;
		return -1;
	}
	return fd;
}

static int handle_accept(int fd, uint32_t mask, void *data) {
	struct sweets_ipc *ipc = data;
	if ((mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) != 0) {
		wlr_log(WLR_ERROR, "IPC listener reported an error");
		return 0;
	}

	for (size_t accepted = 0;
		accepted < SWEETS_IPC_DEFAULT_CONNECTION_LIMIT; accepted++) {
		int client_fd = accept_client(fd);
		if (client_fd >= 0) {
			sweets_ipc_connection_create(ipc, client_fd);
			continue;
		}
		if (errno == EINTR) {
			continue;
		}
		if (errno != EAGAIN && errno != EWOULDBLOCK) {
			wlr_log(WLR_ERROR, "IPC accept failed: %s",
				strerror(errno));
		}
		break;
	}
	return 0;
}

struct sweets_ipc *sweets_ipc_create(struct sweets_compositor *compositor) {
	struct sweets_ipc *ipc = calloc(1, sizeof(*ipc));
	if (ipc == NULL) {
		return NULL;
	}
	ipc->compositor = compositor;
	ipc->fd = -1;
	sweets_ipc_connections_init(
		ipc, compositor->event_loop, dispatch_request, compositor);

	if (!sweets_ipc_socket_path(
		    ipc->path, sizeof(ipc->path), compositor->socket)) {
		wlr_log(WLR_ERROR, "could not resolve IPC socket path");
		free(ipc);
		return NULL;
	}

	int fd = create_listener_socket();
	if (fd < 0) {
		wlr_log(WLR_ERROR, "IPC socket creation failed: %s",
			strerror(errno));
		free(ipc);
		return NULL;
	}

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
		wlr_log(WLR_ERROR, "IPC bind failed for %s: %s", ipc->path,
			strerror(errno));
		close(fd);
		free(ipc);
		return NULL;
	}
	if (listen(fd, SWEETS_IPC_DEFAULT_CONNECTION_LIMIT) < 0) {
		wlr_log(WLR_ERROR, "IPC listen failed: %s", strerror(errno));
		close(fd);
		unlink(ipc->path);
		free(ipc);
		return NULL;
	}

	ipc->source = wl_event_loop_add_fd(compositor->event_loop, fd,
		WL_EVENT_READABLE, handle_accept, ipc);
	if (ipc->source == NULL) {
		close(fd);
		unlink(ipc->path);
		free(ipc);
		return NULL;
	}

	ipc->fd = fd;
	if (setenv("SWEETS_SOCKET", ipc->path, true) < 0) {
		wlr_log(WLR_ERROR, "could not export SWEETS_SOCKET: %s",
			strerror(errno));
	}
	wlr_log(WLR_INFO, "IPC listening on %s", ipc->path);
	return ipc;
}

void sweets_ipc_destroy(struct sweets_ipc *ipc) {
	if (ipc == NULL) {
		return;
	}
	sweets_ipc_connections_destroy(ipc);
	if (ipc->source != NULL) {
		wl_event_source_remove(ipc->source);
	}
	if (ipc->fd >= 0) {
		close(ipc->fd);
	}
	unlink(ipc->path);
	free(ipc);
}
