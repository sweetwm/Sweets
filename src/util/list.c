#include "sweets/list.h"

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
