#include <assert.h>
#include <wayland-server-core.h>

#include "layout/transition.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct sweets_view *target_occluded;

bool sweets_layout_view_target_occluded(struct sweets_view *view) {
	return view == target_occluded;
}

static void workspace_init(
	struct sweets_workspace *workspace, enum sweets_layout_kind layout) {
	*workspace = (struct sweets_workspace){.layout = layout};
	wl_list_init(&workspace->views);
	sweets_layout_transition_init(workspace);
	target_occluded = NULL;
}

static void test_immediate_request_applies(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	assert(workspace.layout_transition.active);
	assert(workspace.layout_transition.from == SWEETS_LAYOUT_MONOCLE);
	assert(workspace.layout_transition.to == SWEETS_LAYOUT_TILE);
}

static void test_reversal_is_latest_pending(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	workspace.layout = SWEETS_LAYOUT_TILE;
	assert(sweets_layout_transition_request(&workspace,
		       SWEETS_LAYOUT_MONOCLE,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);
	assert(sweets_layout_transition_requested(&workspace) ==
		SWEETS_LAYOUT_MONOCLE);

	enum sweets_layout_kind next;
	assert(sweets_layout_transition_take_settled(&workspace, &next));
	assert(next == SWEETS_LAYOUT_MONOCLE);
	assert(!workspace.layout_transition.active);
}

static void test_busy_transition_cannot_dispatch(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	struct sweets_view view = {.txn.member = true};
	wl_list_init(&view.link);
	wl_list_insert(&workspace.views, &view.link);

	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	workspace.layout = SWEETS_LAYOUT_TILE;
	assert(sweets_layout_transition_request(&workspace,
		       SWEETS_LAYOUT_MONOCLE,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);

	enum sweets_layout_kind next;
	assert(!sweets_layout_transition_take_settled(&workspace, &next));
	view.txn.member = false;
	view.move_anim.active = true;
	assert(!sweets_layout_transition_take_settled(&workspace, &next));
	view.move_anim.active = false;
	assert(sweets_layout_transition_take_settled(&workspace, &next));
	assert(next == SWEETS_LAYOUT_MONOCLE);

	wl_list_remove(&view.link);
}

static void test_hidden_monocle_sync_does_not_block_reversal(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_GRID);
	struct sweets_view view = {
		.pending_dirty = true,
		.txn.late_reveal = true,
	};
	wl_list_init(&view.link);
	wl_list_insert(&workspace.views, &view.link);

	assert(sweets_layout_transition_request(&workspace,
		       SWEETS_LAYOUT_MONOCLE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_GRID,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);

	enum sweets_layout_kind next;
	assert(!sweets_layout_transition_take_settled(&workspace, &next));
	target_occluded = &view;
	assert(sweets_layout_transition_take_settled(&workspace, &next));
	assert(next == SWEETS_LAYOUT_GRID);

	wl_list_remove(&view.link);
}

static void test_latest_request_replaces_pending(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	workspace.layout = SWEETS_LAYOUT_TILE;
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_GRID,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);
	assert(sweets_layout_transition_request(&workspace,
		       SWEETS_LAYOUT_COLUMNS,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);
	assert(sweets_layout_transition_requested(&workspace) ==
		SWEETS_LAYOUT_COLUMNS);

	enum sweets_layout_kind next;
	assert(sweets_layout_transition_take_settled(&workspace, &next));
	assert(next == SWEETS_LAYOUT_COLUMNS);
}

static void test_current_target_cancels_pending(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	workspace.layout = SWEETS_LAYOUT_TILE;
	assert(sweets_layout_transition_request(&workspace,
		       SWEETS_LAYOUT_MONOCLE,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_DEFER);
	assert(sweets_layout_transition_requested(&workspace) ==
		SWEETS_LAYOUT_TILE);

	enum sweets_layout_kind next;
	assert(!sweets_layout_transition_take_settled(&workspace, &next));
	assert(!workspace.layout_transition.active);
}

static void test_disabled_coordination_preserves_immediate_changes(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       false) == SWEETS_LAYOUT_TRANSITION_APPLY);
	assert(!workspace.layout_transition.active);
	workspace.layout = SWEETS_LAYOUT_TILE;
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       false) == SWEETS_LAYOUT_TRANSITION_IGNORE);
}

static void test_spam_keeps_only_the_latest_target(void) {
	struct sweets_workspace workspace;
	workspace_init(&workspace, SWEETS_LAYOUT_MONOCLE);
	assert(sweets_layout_transition_request(&workspace, SWEETS_LAYOUT_TILE,
		       true) == SWEETS_LAYOUT_TRANSITION_APPLY);
	workspace.layout = SWEETS_LAYOUT_TILE;
	for (int i = 0; i < 101; i++) {
		enum sweets_layout_kind kind =
			i % 2 == 0 ? SWEETS_LAYOUT_MONOCLE : SWEETS_LAYOUT_TILE;
		sweets_layout_transition_request(&workspace, kind, true);
	}
	assert(sweets_layout_transition_requested(&workspace) ==
		SWEETS_LAYOUT_MONOCLE);

	enum sweets_layout_kind next;
	assert(sweets_layout_transition_take_settled(&workspace, &next));
	assert(next == SWEETS_LAYOUT_MONOCLE);
}

int main(void) {
	test_immediate_request_applies();
	test_reversal_is_latest_pending();
	test_busy_transition_cannot_dispatch();
	test_hidden_monocle_sync_does_not_block_reversal();
	test_latest_request_replaces_pending();
	test_current_target_cancels_pending();
	test_disabled_coordination_preserves_immediate_changes();
	test_spam_keeps_only_the_latest_target();
	return 0;
}
