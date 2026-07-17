#include "ipc/client/io.h"

#include <errno.h>
#include <sys/socket.h>

bool sweets_ipc_client_send_all(int fd, const void *data, size_t len) {
	const char *bytes = data;
	size_t offset = 0;
	while (offset < len) {
		ssize_t written =
			send(fd, bytes + offset, len - offset, MSG_NOSIGNAL);
		if (written > 0) {
			offset += (size_t)written;
			continue;
		}
		if (written < 0 && errno == EINTR) {
			continue;
		}
		return false;
	}
	return true;
}

ssize_t sweets_ipc_client_recv(int fd, void *buf, size_t len) {
	ssize_t received;
	do {
		received = recv(fd, buf, len, 0);
	} while (received < 0 && errno == EINTR);
	return received;
}
