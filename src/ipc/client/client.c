#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#include "ipc/transport/socket_path.h"

#define SWEETS_CTL_BUF 4096

// Resolve the socket path: prefer $SWEETS_SOCKET (exported by the compositor to
// its children), else derive it from $WAYLAND_DISPLAY
static bool resolve_path(char *buf, size_t len) {
	const char *env = getenv("SWEETS_SOCKET");
	if (env != NULL && env[0] != '\0') {
		if (strlen(env) >= len) {
			return false;
		}
		snprintf(buf, len, "%s", env);
		return true;
	}
	return sweets_ipc_socket_path(buf, len, getenv("WAYLAND_DISPLAY"));
}

int main(int argc, char *argv[]) {
	if (argc < 2) {
		fprintf(stderr,
			"Usage: %s <command> [args...]\n"
			"  e.g. %s version | config | config-sources | "
			"config-error | outputs | output DP-1 | "
			"output DP-1 scale 1.5 | output all power off | "
			"inputs | input ELAN | input ELAN accel_speed -0.25 | "
			"views | workspace 2 | "
			"action toggle_floating | action workspace 3 | "
			"action layout tabbed | action spawn foot | "
			"subscribe focus view workspace layout\n",
			argv[0], argv[0]);
		return 2;
	}

	char path[256];
	if (!resolve_path(path, sizeof(path))) {
		fprintf(stderr, "sweetctl: cannot resolve socket "
				"(set SWEETS_SOCKET or WAYLAND_DISPLAY)\n");
		return 2;
	}

	// Join argv[1..] into a single request line
	char request[SWEETS_CTL_BUF];
	size_t off = 0;
	for (int i = 1; i < argc; i++) {
		int w = snprintf(request + off, sizeof(request) - off, "%s%s",
			i > 1 ? " " : "", argv[i]);
		if (w < 0 || (size_t)w >= sizeof(request) - off) {
			fprintf(stderr, "sweetctl: request too long\n");
			return 2;
		}
		off += (size_t)w;
	}

	int fd = socket(AF_UNIX, SOCK_STREAM, 0);
	if (fd < 0) {
		perror("sweetctl: socket");
		return 1;
	}
	struct sockaddr_un addr = {0};
	addr.sun_family = AF_UNIX;
	size_t path_len = strlen(path);
	if (path_len >= sizeof(addr.sun_path)) {
		fprintf(stderr, "sweetctl: socket path too long: %s\n", path);
		close(fd);
		return 1;
	}
	memcpy(addr.sun_path, path, path_len + 1);
	if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
		fprintf(stderr,
			"sweetctl: cannot connect to %s (is Sweets "
			"running?)\n",
			path);
		close(fd);
		return 1;
	}

	if (send(fd, request, off, 0) < 0) {
		perror("sweetctl: send");
		close(fd);
		return 1;
	}

	char response[SWEETS_CTL_BUF];
	char head[4] = {0};
	bool is_error = false;
	bool first = true;
	ssize_t n;
	while ((n = recv(fd, response, sizeof(response), 0)) > 0) {
		if (first) {
			size_t k = n < 3 ? (size_t)n : 3;
			memcpy(head, response, k);
			is_error = strcmp(head, "ERR") == 0;
			first = false;
		}
		fwrite(response, 1, (size_t)n, stdout);
		fflush(stdout);
	}
	close(fd);

	return is_error ? 1 : 0;
}
