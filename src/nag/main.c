#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "nag.h"

// Read all of stdin into an owned string, trimming trailing whitespace
static char *read_all_stdin(void) {
	size_t cap = 4096;
	size_t len = 0;
	char *buf = malloc(cap);
	if (buf == NULL) {
		return NULL;
	}
	for (;;) {
		if (len + 1 >= cap) {
			cap *= 2;
			char *grown = realloc(buf, cap);
			if (grown == NULL) {
				free(buf);
				return NULL;
			}
			buf = grown;
		}
		ssize_t n = read(STDIN_FILENO, buf + len, cap - len - 1);
		if (n < 0) {
			if (errno == EINTR) {
				continue;
			}
			free(buf);
			return NULL;
		}
		if (n == 0) {
			break;
		}
		len += (size_t)n;
	}
	while (len > 0 &&
		(buf[len - 1] == '\n' || buf[len - 1] == '\r' ||
			buf[len - 1] == ' ' || buf[len - 1] == '\t')) {
		len--;
	}
	buf[len] = '\0';
	return buf;
}

static void nag_finish(struct sweets_nag *nag) {
	struct sweets_nag_bar *bar, *tmp;
	wl_list_for_each_safe (bar, tmp, &nag->bars, link) {
		sweets_nag_bar_destroy(bar);
	}
	sweets_nag_registry_finish(nag);
	if (nag->display != NULL) {
		wl_display_disconnect(nag->display);
	}
	free(nag->message);
}

int main(void) {
	struct sweets_nag nag = {
		.title = "Sweets configuration error",
		.running = true,
	};
	wl_list_init(&nag.bars);

	nag.message = read_all_stdin();
	if (nag.message == NULL || nag.message[0] == '\0') {
		fprintf(stderr, "sweets-nag: no message on stdin\n");
		free(nag.message);
		return 1;
	}

	nag.display = wl_display_connect(NULL);
	if (nag.display == NULL) {
		fprintf(stderr, "sweets-nag: cannot connect to Wayland\n");
		free(nag.message);
		return 1;
	}

	sweets_nag_registry_init(&nag);
	// First roundtrip binds globals; the second delivers seat capabilities
	wl_display_roundtrip(nag.display);
	wl_display_roundtrip(nag.display);

	if (nag.compositor == NULL || nag.shm == NULL ||
		nag.layer_shell == NULL) {
		fprintf(stderr,
			"sweets-nag: compositor lacks layer-shell or shm\n");
		nag_finish(&nag);
		return 1;
	}

	// Build a bar on every output the registry advertised
	sweets_nag_materialize_all(&nag);
	if (wl_list_empty(&nag.bars)) {
		fprintf(stderr, "sweets-nag: no outputs to show on\n");
		nag_finish(&nag);
		return 1;
	}

	while (nag.running && wl_display_dispatch(nag.display) != -1) {
	}

	nag_finish(&nag);
	return 0;
}
