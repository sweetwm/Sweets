#include <stdio.h>
#include <stdlib.h>
#include <sys/un.h>

#include "ipc/transport/socket_path.h"

bool sweets_ipc_socket_path(char *buf, size_t len, const char *display) {
	const char *runtime = getenv("XDG_RUNTIME_DIR");
	if (runtime == NULL || runtime[0] == '\0' || display == NULL ||
		display[0] == '\0') {
		return false;
	}
	int written = snprintf(buf, len, "%s/sweets-%s.sock", runtime, display);
	// Must fit, and must fit a sockaddr_un.sun_path as well
	if (written < 0 || (size_t)written >= len ||
		(size_t)written >=
			sizeof(((struct sockaddr_un *)0)->sun_path)) {
		return false;
	}
	return true;
}
