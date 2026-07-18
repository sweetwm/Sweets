#define _GNU_SOURCE // NOLINT(bugprone-reserved-identifier)

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "ipc/ipc.h"
#include "ipc/transport/connection.h"
#include "ipc/transport/protocol.h"
#include "ipc/transport/security.h"
#include "ipc/transport/socket_path.h"
#include "util/util.h"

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

static bool prepare_socket_path(const char *path, uid_t expected_uid) {
	struct stat state;
	if (lstat(path, &state) < 0) {
		return errno == ENOENT;
	}
	if (!S_ISSOCK(state.st_mode) || state.st_uid != expected_uid) {
		errno = EEXIST;
		return false;
	}
	return unlink(path) == 0;
}

static bool record_socket_identity(struct sweets_ipc *ipc, uid_t expected_uid) {
	struct stat state;
	if (lstat(ipc->path, &state) < 0) {
		return false;
	}
	if (!S_ISSOCK(state.st_mode) || state.st_uid != expected_uid ||
		(state.st_mode & 0777) != (S_IRUSR | S_IWUSR)) {
		errno = EACCES;
		return false;
	}
	ipc->socket_device = state.st_dev;
	ipc->socket_inode = state.st_ino;
	ipc->socket_bound = true;
	return true;
}

static void unlink_bound_socket(struct sweets_ipc *ipc) {
	if (!ipc->socket_bound) {
		return;
	}
	struct stat state;
	if (lstat(ipc->path, &state) < 0) {
		if (errno != ENOENT) {
			wlr_log(WLR_ERROR, "could not inspect IPC socket: %s",
				strerror(errno));
		}
	} else if (S_ISSOCK(state.st_mode) &&
		   state.st_dev == ipc->socket_device &&
		   state.st_ino == ipc->socket_inode) {
		if (unlink(ipc->path) < 0) {
			wlr_log(WLR_ERROR, "could not remove IPC socket: %s",
				strerror(errno));
		}
	} else {
		wlr_log(WLR_INFO,
			"preserving replaced IPC socket path during teardown");
	}
	ipc->socket_bound = false;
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
			if (!sweets_ipc_peer_is_authorized(
				    client_fd, ipc->owner_uid)) {
				wlr_log(WLR_INFO,
					"rejected unauthorized IPC peer: %s",
					strerror(errno));
				close(client_fd);
				continue;
			}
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
	if (unsetenv("SWEETS_SOCKET") < 0) {
		wlr_log(WLR_ERROR,
			"could not clear inherited SWEETS_SOCKET: %s",
			strerror(errno));
		return NULL;
	}
	if (!sweets_ipc_peer_credentials_supported()) {
		wlr_log(WLR_ERROR,
			"IPC disabled: peer credentials are unsupported");
		return NULL;
	}

	uid_t effective_uid = geteuid();
	const char *runtime_dir = getenv("XDG_RUNTIME_DIR");
	if (!sweets_ipc_runtime_dir_is_secure(runtime_dir, effective_uid)) {
		wlr_log(WLR_ERROR,
			"IPC disabled: XDG_RUNTIME_DIR must be an absolute, "
			"owner-only, writable directory owned by uid %lu: %s",
			(unsigned long)effective_uid, strerror(errno));
		return NULL;
	}

	struct sweets_ipc *ipc = calloc(1, sizeof(*ipc));
	if (ipc == NULL) {
		return NULL;
	}
	ipc->compositor = compositor;
	ipc->fd = -1;
	ipc->owner_uid = effective_uid;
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

	if (!prepare_socket_path(ipc->path, effective_uid)) {
		wlr_log(WLR_ERROR, "refusing IPC socket path %s: %s", ipc->path,
			strerror(errno));
		close(fd);
		free(ipc);
		return NULL;
	}
	if (bind(fd, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
		wlr_log(WLR_ERROR, "IPC bind failed for %s: %s", ipc->path,
			strerror(errno));
		close(fd);
		free(ipc);
		return NULL;
	}
	if (chmod(ipc->path, S_IRUSR | S_IWUSR) < 0 ||
		!record_socket_identity(ipc, effective_uid)) {
		int saved_errno = errno;
		wlr_log(WLR_ERROR, "could not secure IPC socket %s: %s",
			ipc->path, strerror(saved_errno));
		close(fd);
		unlink(ipc->path);
		free(ipc);
		errno = saved_errno;
		return NULL;
	}
	if (listen(fd, SWEETS_IPC_DEFAULT_CONNECTION_LIMIT) < 0) {
		wlr_log(WLR_ERROR, "IPC listen failed: %s", strerror(errno));
		close(fd);
		unlink_bound_socket(ipc);
		free(ipc);
		return NULL;
	}

	ipc->source = wl_event_loop_add_fd(compositor->event_loop, fd,
		WL_EVENT_READABLE, handle_accept, ipc);
	if (ipc->source == NULL) {
		close(fd);
		unlink_bound_socket(ipc);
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
	unlink_bound_socket(ipc);
	const char *exported_socket = getenv("SWEETS_SOCKET");
	if (exported_socket != NULL &&
		strcmp(exported_socket, ipc->path) == 0 &&
		unsetenv("SWEETS_SOCKET") < 0) {
		wlr_log(WLR_ERROR, "could not clear SWEETS_SOCKET: %s",
			strerror(errno));
	}
	free(ipc);
}
