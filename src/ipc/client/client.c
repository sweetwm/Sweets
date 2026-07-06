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

static int read_response_json(int fd) {
	char *resp = NULL;
	size_t len = 0, cap = 0;
	char chunk[SWEETS_CTL_BUF];
	ssize_t n;
	while ((n = recv(fd, chunk, sizeof(chunk), 0)) > 0) {
		if (len + (size_t)n > cap) {
			size_t want = cap != 0 ? cap : SWEETS_CTL_BUF;
			while (want < len + (size_t)n) {
				want *= 2;
			}
			char *grown = realloc(resp, want);
			if (grown == NULL) {
				free(resp);
				fprintf(stderr, "sweetctl: out of memory\n");
				return 1;
			}
			resp = grown;
			cap = want;
		}
		memcpy(resp + len, chunk, (size_t)n);
		len += (size_t)n;
	}

	bool is_error = len >= 3 && memcmp(resp, "ERR", 3) == 0;
	if (is_error) {
		// message follows "ERR "; fall back to the raw reply if
		// malformed
		const char *msg = len > 4 ? resp + 4 : resp;
		fprintf(stderr, "sweetctl: ");
		fwrite(msg, 1, len - (size_t)(msg - resp), stderr);
		free(resp);
		return 1;
	}
	const char *nl = resp != NULL ? memchr(resp, '\n', len) : NULL;
	if (nl != NULL) {
		const char *body = nl + 1;
		fwrite(body, 1, len - (size_t)(body - resp), stdout);
	}
	free(resp);
	return 0;
}

int main(int argc, char *argv[]) {
	if (argc < 2) {
		fprintf(stderr,
			"Usage: %s [-j|--json] <command> [args...]\n"
			"  e.g. %s version | config | config-sources | "
			"config-error | outputs | output DP-1 | "
			"output DP-1 scale 1.5 | output all power off | "
			"inputs | input ELAN | input ELAN accel_speed -0.25 | "
			"views | workspace 2 | "
			"action toggle_floating | action workspace 3 | "
			"action layout monocle | action spawn foot | "
			"subscribe focus view workspace layout\n"
			"  -j/--json makes read queries emit JSON on stdout\n"
			"  run '%s help' for the full command list\n",
			argv[0], argv[0], argv[0]);
		return 2;
	}

	// -j/--json
	bool json =
		strcmp(argv[1], "-j") == 0 || strcmp(argv[1], "--json") == 0;
	if (json && argc < 3) {
		fprintf(stderr, "sweetctl: --json requires a command\n");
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

	if (json) {
		int rc = read_response_json(fd);
		close(fd);
		return rc;
	}

	// Default: stream the raw response through (keeps `subscribe` live)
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
