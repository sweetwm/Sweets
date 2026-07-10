#include <assert.h>
#include <stdlib.h>
#include <wayland-server-core.h>

#include "shell/navigation/restore.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct sweets_workspace *sweets_special_workspace(
	struct sweets_compositor *compositor) {
	(void)compositor;
	return NULL;
}

static struct sweets_view *mk(int id) {
	struct sweets_view *v = calloc(1, sizeof(*v));
	assert(v != NULL);
	v->tile_w = id;
	return v;
}

static void append(struct sweets_workspace *ws, struct sweets_view *v) {
	wl_list_insert(ws->views.prev, &v->link);
	v->workspace = ws;
}

static int order(struct sweets_workspace *ws, int *out, int max) {
	int n = 0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		assert(n < max);
		out[n++] = v->tile_w;
	}
	return n;
}

static struct sweets_view *by_id(struct sweets_view **all, int count, int id) {
	for (int i = 0; i < count; i++) {
		if (all[i]->tile_w == id) {
			return all[i];
		}
	}
	return NULL;
}

static int build(struct sweets_workspace *ws, struct sweets_view **all) {
	wl_list_init(&ws->views);
	int ids[] = {5, 4, 3, 2, 1};
	int n = (int)(sizeof(ids) / sizeof(ids[0]));
	for (int i = 0; i < n; i++) {
		all[i] = mk(ids[i]);
		append(ws, all[i]);
	}
	return n;
}

static void free_all(struct sweets_view **all, int count) {
	for (int i = 0; i < count; i++) {
		free(all[i]);
	}
}

static void test_exact_restore(void) {
	struct sweets_workspace ws = {0};
	struct sweets_view *all[8];
	int n = build(&ws, all);

	struct sweets_view *v = by_id(all, n, 3); // predecessor is id 4
	struct sweets_workspace elsewhere = {0};
	wl_list_init(&elsewhere.views);

	sweets_view_slot_remember(v, &ws, &elsewhere);
	assert(v->restore_ws == &ws);
	assert(v->restore_prev == by_id(all, n, 4));

	wl_list_remove(&v->link);	       // it leaves
	sweets_view_slot_insert(v, &ws, 1, 0); // and comes straight back

	int out[8];
	assert(order(&ws, out, 8) == 5);
	assert(out[0] == 5 && out[1] == 4 && out[2] == 3 && out[3] == 2 &&
		out[4] == 1);
	assert(v->restore_ws == NULL && v->restore_prev == NULL); // consumed
	free_all(all, n);
}

static void test_master_restore(void) {
	struct sweets_workspace ws = {0};
	struct sweets_view *all[8];
	int n = build(&ws, all);

	struct sweets_view *v = by_id(all, n, 5); // first: no predecessor
	struct sweets_workspace elsewhere = {0};

	sweets_view_slot_remember(v, &ws, &elsewhere);
	assert(v->restore_prev == NULL);
	wl_list_remove(&v->link);
	sweets_view_slot_insert(v, &ws, 1, 0);

	int out[8];
	assert(order(&ws, out, 8) == 5);
	assert(out[0] == 5);
	free_all(all, n);
}

static void test_predecessor_gone_fallback(void) {
	struct sweets_workspace ws = {0};
	struct sweets_view *all[8];
	int n = build(&ws, all);

	struct sweets_view *v = by_id(all, n, 3);
	struct sweets_workspace elsewhere = {0};
	sweets_view_slot_remember(v, &ws, &elsewhere); // remembers prev id 4
	wl_list_remove(&v->link);

	// The remembered neighbor id 4 leaves too
	struct sweets_view *pred = by_id(all, n, 4);
	wl_list_remove(&pred->link);

	sweets_view_slot_insert(v, &ws, 1, 0); // anchor gone -> top of stack

	int out[8];
	assert(order(&ws, out, 8) == 4);
	assert(out[0] == 5 && out[1] == 3); // right after the master
	free_all(all, n);
}

static void test_foreign_enters_from_edge(void) {
	struct sweets_workspace ws = {0};
	struct sweets_view *all[8];
	int n = build(&ws, all);

	struct sweets_view *r = mk(9);
	sweets_view_slot_insert(r, &ws, 1, 0);
	int out[8];
	assert(order(&ws, out, 8) == 6);
	assert(out[0] == 9 && out[1] == 5);

	struct sweets_view *l = mk(8);
	sweets_view_slot_insert(l, &ws, -1, 0);
	assert(order(&ws, out, 8) == 7);
	assert(out[6] == 8);

	free(r);
	free(l);
	free_all(all, n);
}

static void test_bounce_keeps_original(void) {
	struct sweets_workspace home = {0};
	struct sweets_view *all[8];
	int n = build(&home, all);

	struct sweets_view *v = by_id(all, n, 3);
	struct sweets_workspace away = {0};
	wl_list_init(&away.views);

	sweets_view_slot_remember(v, &home, &away);
	struct sweets_view *saved_prev = v->restore_prev;
	wl_list_remove(&v->link);
	sweets_view_slot_insert(v, &away, 1, 0); // foreign: no consume

	sweets_view_slot_remember(v, &away, &home);
	assert(v->restore_ws == &home);
	assert(v->restore_prev == saved_prev);

	wl_list_remove(&v->link);
	sweets_view_slot_insert(v, &home, 1, 0);
	int out[8];
	assert(order(&home, out, 8) == 5);
	assert(out[0] == 5 && out[1] == 4 && out[2] == 3);
	free_all(all, n);
}

// Empty target: land at the front
static void test_empty_target(void) {
	struct sweets_workspace ws = {0};
	wl_list_init(&ws.views);
	struct sweets_view *v = mk(1);
	sweets_view_slot_insert(v, &ws, 1, 0);
	int out[4];
	assert(order(&ws, out, 4) == 1);
	assert(out[0] == 1);
	free(v);
}

int main(void) {
	test_exact_restore();
	test_master_restore();
	test_predecessor_gone_fallback();
	test_foreign_enters_from_edge();
	test_bounce_keeps_original();
	test_empty_target();
	return 0;
}
