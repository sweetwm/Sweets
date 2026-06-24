#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "nag.h"

static int hex_nibble(char c) {
	if (c >= '0' && c <= '9') {
		return c - '0';
	}
	if (c >= 'a' && c <= 'f') {
		return c - 'a' + 10;
	}
	if (c >= 'A' && c <= 'F') {
		return c - 'A' + 10;
	}
	return -1;
}

static void parse_hex_color(const char *spec, double out[4]) {
	if (spec == NULL) {
		return;
	}
	if (spec[0] == '#') {
		spec++;
	}
	size_t len = strlen(spec);
	if (len != 6 && len != 8) {
		return;
	}
	int channels[4] = {0, 0, 0, 255};
	for (size_t i = 0; i < len; i += 2) {
		int hi = hex_nibble(spec[i]);
		int lo = hex_nibble(spec[i + 1]);
		if (hi < 0 || lo < 0) {
			return;
		}
		channels[i / 2] = hi * 16 + lo;
	}
	for (int i = 0; i < 4; i++) {
		out[i] = channels[i] / 255.0;
	}
}

static void style_defaults(struct sweets_nag_style *style) {
	const double bg[4] = {0.42, 0.07, 0.07, 1.0};
	const double accent[4] = {0.93, 0.27, 0.27, 1.0};
	const double text[4] = {1.0, 1.0, 1.0, 1.0};
	for (int i = 0; i < 4; i++) {
		style->bg[i] = bg[i];
		style->accent[i] = accent[i];
		style->text[i] = text[i];
	}
	style->font = NULL;
}

static void parse_args(struct sweets_nag *nag, int argc, char **argv) {
	for (int i = 1; i + 1 < argc; i++) {
		if (strcmp(argv[i], "--bg") == 0) {
			parse_hex_color(argv[++i], nag->style.bg);
		} else if (strcmp(argv[i], "--text") == 0) {
			parse_hex_color(argv[++i], nag->style.text);
		} else if (strcmp(argv[i], "--accent") == 0) {
			parse_hex_color(argv[++i], nag->style.accent);
		} else if (strcmp(argv[i], "--font") == 0) {
			nag->style.font = argv[++i];
		}
	}
}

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

int main(int argc, char **argv) {
	struct sweets_nag nag = {
		.title = "Sweets configuration error",
		.running = true,
	};
	wl_list_init(&nag.bars);
	style_defaults(&nag.style);
	parse_args(&nag, argc, argv);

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
