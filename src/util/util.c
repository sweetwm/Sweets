#include "util/util.h"

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <math.h>
#include <stdlib.h>

bool sweets_fd_set_cloexec_nonblock(int fd) {
	int fl = fcntl(fd, F_GETFL, 0);
	if (fl < 0 || fcntl(fd, F_SETFL, fl | O_NONBLOCK) < 0) {
		return false;
	}
	int fd_fl = fcntl(fd, F_GETFD, 0);
	if (fd_fl < 0 || fcntl(fd, F_SETFD, fd_fl | FD_CLOEXEC) < 0) {
		return false;
	}
	return true;
}

// Placeholders mark each node's slot, so even adjacent nodes swap correctly:
// detach both, then drop each node into the other's marked slot
void sweets_list_swap(struct wl_list *a, struct wl_list *b) {
	struct wl_list a_slot, b_slot;
	wl_list_insert(a, &a_slot);
	wl_list_remove(a);
	wl_list_insert(b, &b_slot);
	wl_list_remove(b);
	wl_list_insert(b_slot.prev, a);
	wl_list_remove(&b_slot);
	wl_list_insert(a_slot.prev, b);
	wl_list_remove(&a_slot);
}

bool sweets_parse_int(const char *text, int *value) {
	if (text == NULL || value == NULL) {
		return false;
	}
	errno = 0;
	char *end = NULL;
	long parsed = strtol(text, &end, 10);
	if (errno != 0 || end == text || *end != '\0' || parsed < INT_MIN ||
		parsed > INT_MAX) {
		return false;
	}
	*value = (int)parsed;
	return true;
}

bool sweets_parse_finite_double(const char *text, double *value) {
	if (text == NULL || value == NULL) {
		return false;
	}
	errno = 0;
	char *end = NULL;
	double parsed = strtod(text, &end);
	if (errno != 0 || end == text || *end != '\0' || !isfinite(parsed)) {
		return false;
	}
	*value = parsed;
	return true;
}

bool sweets_round_to_int(double value, int *rounded) {
	if (rounded == NULL || !isfinite(value)) {
		return false;
	}
	double result = round(value);
	if (result < INT_MIN || result > INT_MAX) {
		return false;
	}
	*rounded = (int)result;
	return true;
}

void sweets_json_write_string(FILE *out, const char *s) {
	fputc('"', out);
	if (s != NULL) {
		for (const unsigned char *c = (const unsigned char *)s;
			*c != '\0'; c++) {
			switch (*c) {
			case '"':
				fputs("\\\"", out);
				break;
			case '\\':
				fputs("\\\\", out);
				break;
			case '\n':
				fputs("\\n", out);
				break;
			case '\r':
				fputs("\\r", out);
				break;
			case '\t':
				fputs("\\t", out);
				break;
			case '\b':
				fputs("\\b", out);
				break;
			case '\f':
				fputs("\\f", out);
				break;
			default:
				// Escape remaining control chars; pass UTF-8
				// through
				if (*c < 0x20) {
					fprintf(out, "\\u%04x", *c);
				} else {
					fputc(*c, out);
				}
			}
		}
	}
	fputc('"', out);
}

const char *sweets_json_bool(bool value) {
	return value ? "true" : "false";
}
