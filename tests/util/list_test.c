#include <assert.h>
#include <wayland-server-core.h>

#include "util/list.h"

struct node {
	int id;
	struct wl_list link;
};

// Collect ids in list order into out[]; returns the count
static int collect(struct wl_list *list, int *out, int max) {
	int n = 0;
	struct node *node;
	wl_list_for_each (node, list, link) {
		assert(n < max);
		out[n++] = node->id;
	}
	return n;
}

int main(void) {
	struct wl_list list;
	struct node nodes[4];
	int order[4];

	// Build 0 -> 1 -> 2 -> 3
	for (int i = 0; i < 4; i++) {
		nodes[i].id = i;
	}
	wl_list_init(&list);
	for (int i = 0; i < 4; i++) {
		wl_list_insert(list.prev, &nodes[i].link);
	}

	// Swap non-adjacent nodes 0 and 2 -> 2 1 0 3
	sweets_list_swap(&nodes[0].link, &nodes[2].link);
	assert(collect(&list, order, 4) == 4);
	assert(order[0] == 2 && order[1] == 1 && order[2] == 0 &&
		order[3] == 3);

	// Swap adjacent nodes now at positions 1 and 2 (ids 1 and 0) -> 2 0 1 3
	sweets_list_swap(&nodes[1].link, &nodes[0].link);
	assert(collect(&list, order, 4) == 4);
	assert(order[0] == 2 && order[1] == 0 && order[2] == 1 &&
		order[3] == 3);

	// Swap head and tail -> 3 0 1 2.
	sweets_list_swap(&nodes[2].link, &nodes[3].link);
	assert(collect(&list, order, 4) == 4);
	assert(order[0] == 3 && order[1] == 0 && order[2] == 1 &&
		order[3] == 2);

	return 0;
}
