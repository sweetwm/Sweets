#include <assert.h>
#include <stdbool.h>
#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "output/output.h"
#include "shell/view/transaction_pacing.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static int frame_done_count;

bool sweets_view_send_frame_done(struct sweets_view *view) {
	(void)view;
	frame_done_count++;
	return true;
}

int main(void) {
	assert(!sweets_txn_resize_origin_merge(false, false));
	assert(sweets_txn_resize_origin_merge(false, true));
	assert(sweets_txn_resize_origin_merge(true, false));
	assert(sweets_txn_resize_origin_merge(true, true));

	assert(!sweets_txn_release_resize_snapshot(false, false));
	assert(!sweets_txn_release_resize_snapshot(true, false));
	assert(!sweets_txn_release_resize_snapshot(true, true));
	assert(sweets_txn_release_resize_snapshot(false, true));

	struct sweets_compositor compositor = {0};
	wl_list_init(&compositor.txn_views);
	struct sweets_output output = {.compositor = &compositor};
	struct sweets_output other_output = {.compositor = &compositor};
	struct sweets_workspace workspace = {.output = &output};
	struct sweets_workspace other_workspace = {.output = &other_output};
	struct sweets_view waiting = {
		.workspace = &workspace,
		.txn.in_round = true,
		.txn.configured = true,
	};
	struct sweets_view ready = {
		.workspace = &workspace,
		.txn.in_round = true,
		.txn.configured = true,
		.txn.ready = true,
	};
	struct sweets_view queued = {
		.workspace = &workspace,
		.txn.configured = true,
	};
	struct sweets_view unconfigured = {
		.workspace = &workspace,
		.txn.in_round = true,
	};
	struct sweets_view elsewhere = {
		.workspace = &other_workspace,
		.txn.in_round = true,
		.txn.configured = true,
	};

	wl_list_insert(&compositor.txn_views, &waiting.txn.link);
	wl_list_insert(&compositor.txn_views, &ready.txn.link);
	wl_list_insert(&compositor.txn_views, &queued.txn.link);
	wl_list_insert(&compositor.txn_views, &unconfigured.txn.link);
	wl_list_insert(&compositor.txn_views, &elsewhere.txn.link);

	assert(!sweets_txn_round_ready(&compositor));
	assert(sweets_txn_pace_output(&output));
	assert(frame_done_count == 1);
	assert(sweets_txn_pace_output(&other_output));
	assert(frame_done_count == 2);

	waiting.txn.ready = true;
	elsewhere.txn.in_round = false;
	unconfigured.txn.ready = true;
	assert(sweets_txn_round_ready(&compositor));
	assert(!sweets_txn_pace_output(&output));
	assert(!sweets_txn_pace_output(&other_output));
	assert(frame_done_count == 2);
	assert(!sweets_txn_pace_output(NULL));
	return 0;
}
