#ifndef SWEETS_UTIL_H
#define SWEETS_UTIL_H

#include <stdbool.h>
#include <stdio.h>
#include <wayland-server-core.h>

bool sweets_fd_set_cloexec_nonblock(int fd);

// Swap the positions of two distinct nodes within the same circular
// doubly-linked list
void sweets_list_swap(struct wl_list *a, struct wl_list *b);

bool sweets_parse_int(const char *text, int *value);
bool sweets_parse_finite_double(const char *text, double *value);
bool sweets_round_to_int(double value, int *rounded);

void sweets_json_write_string(FILE *out, const char *s);

// "true"/"false" literal for hand-built JSON
const char *sweets_json_bool(bool value);

#endif
