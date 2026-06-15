#ifndef SWEETS_LIST_H
#define SWEETS_LIST_H

#include <wayland-server-core.h>

// Swap the positions of two distinct nodes within the same circular
// doubly-linked list
void sweets_list_swap(struct wl_list *a, struct wl_list *b);

#endif
