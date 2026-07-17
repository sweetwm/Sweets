#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#include "ipc/client/io.h"
#include "ipc/transport/protocol.h"
#include "ipc/transport/security.h"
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
	if (!sweets_ipc_runtime_dir_is_secure(
		    getenv("XDG_RUNTIME_DIR"), geteuid())) {
		return false;
	}
	return sweets_ipc_socket_path(buf, len, getenv("WAYLAND_DISPLAY"));
}

static int read_response_json(int fd) {
	char *resp = NULL;
	size_t len = 0, cap = 0;
	char chunk[SWEETS_CTL_BUF];
	ssize_t n;
	while ((n = sweets_ipc_client_recv(fd, chunk, sizeof(chunk))) > 0) {
		if ((size_t)n > SWEETS_IPC_MAX_RESPONSE_SIZE - len) {
			free(resp);
			fprintf(stderr, "sweetctl: response too large\n");
			return 1;
		}
		if (len + (size_t)n > cap) {
			size_t want = cap != 0 ? cap : SWEETS_CTL_BUF;
			while (want < len + (size_t)n) {
				want = want > SWEETS_IPC_MAX_RESPONSE_SIZE / 2
					       ? SWEETS_IPC_MAX_RESPONSE_SIZE
					       : want * 2;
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
	if (n < 0) {
		free(resp);
		perror("sweetctl: receive");
		return 1;
	}
	if (len == 0) {
		free(resp);
		fprintf(stderr, "sweetctl: empty response\n");
		return 1;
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

static int create_socket(void) {
	int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	if (fd >= 0 || errno != EINVAL) {
		return fd;
	}

	fd = socket(AF_UNIX, SOCK_STREAM, 0);
	if (fd < 0) {
		return -1;
	}
	int flags = fcntl(fd, F_GETFD, 0);
	if (flags < 0 || fcntl(fd, F_SETFD, flags | FD_CLOEXEC) < 0) {
		int saved_errno = errno;
		close(fd);
		errno = saved_errno;
		return -1;
	}
	return fd;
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
			"action layout grid | action spawn foot | "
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
	char request[SWEETS_IPC_MAX_REQUEST_SIZE + 2];
	size_t off = 0;
	for (int i = 1; i < argc; i++) {
		if (strchr(argv[i], '\n') != NULL ||
			strchr(argv[i], '\r') != NULL) {
			fprintf(stderr, "sweetctl: arguments cannot contain "
					"newlines\n");
			return 2;
		}
		size_t arg_len = strlen(argv[i]);
		size_t separator = i > 1 ? 1 : 0;
		if (separator + arg_len > SWEETS_IPC_MAX_REQUEST_SIZE - off) {
			fprintf(stderr, "sweetctl: request too long\n");
			return 2;
		}
		if (separator != 0) {
			request[off++] = ' ';
		}
		memcpy(request + off, argv[i], arg_len);
		off += arg_len;
	}
	request[off++] = '\n';

	int fd = create_socket();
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

	if (!sweets_ipc_client_send_all(fd, request, off)) {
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
	char head[3];
	size_t head_len = 0;
	ssize_t n;
	while ((n = sweets_ipc_client_recv(fd, response, sizeof(response))) >
		0) {
		if (head_len < sizeof(head)) {
			size_t available = (size_t)n;
			size_t copy = sizeof(head) - head_len;
			if (copy > available) {
				copy = available;
			}
			memcpy(head + head_len, response, copy);
			head_len += copy;
		}
		if (fwrite(response, 1, (size_t)n, stdout) != (size_t)n ||
			fflush(stdout) != 0) {
			close(fd);
			return 1;
		}
	}
	close(fd);
	if (n < 0) {
		perror("sweetctl: receive");
		return 1;
	}
	if (head_len == 0) {
		fprintf(stderr, "sweetctl: empty response\n");
		return 1;
	}

	return head_len == sizeof(head) && memcmp(head, "ERR", 3) == 0;
}
