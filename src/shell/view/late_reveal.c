#include "shell/view/late_reveal.h"

#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "anim/view/move.h"
#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "input/input.h"
#include "output/output.h"
#include "shell/view/close.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/transaction_target.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

#define SWEETS_TXN_LATE_REVEAL_TIMEOUT_MS 1000

void sweets_txn_prepare_first_reveals(struct sweets_compositor *compositor) {
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn.link) {
		if (view->revealed || view->workspace == NULL ||
			!sweets_close_snapshots_active(
				compositor, view->workspace)) {
			continue;
		}
		sweets_anim_move_finish_workspace(view->workspace);
		sweets_close_snapshots_supersede(compositor, view->workspace);
	}
}

static void settle(struct sweets_view *view, bool timed_out) {
	if (!view->txn.late_reveal) {
		return;
	}
	if (view->txn.late_reveal_timer != NULL) {
		wl_event_source_timer_update(view->txn.late_reveal_timer, -1);
	}
	view->txn.late_reveal = false;
	view->pending_dirty = false;

	if (view->workspace != NULL) {
		sweets_anim_move_finish_late_reveal(view);
		if (view->workspace->output != NULL) {
			sweets_output_schedule_frame(view->workspace->output);
		}
	} else {
		sweets_view_remove_saved_buffer(view);
	}
	if (view->compositor->seat != NULL) {
		sweets_cursor_refresh_focus(view->compositor->seat);
	}
	sweets_trace_reveal("txn late reveal %s view=%p",
		timed_out ? "fallback" : "ready", (void *)view);
}

static int handle_timeout(void *data) {
	struct sweets_view *view = data;
	wlr_log(WLR_DEBUG, "late reveal timed out; restoring live surface");
	sweets_txn_log_view_target(view, "late reveal timeout");
	settle(view, true);
	return 0;
}

bool sweets_txn_late_reveal_begin(struct sweets_view *view) {
	view->txn.late_reveal = true;
	if (view->txn.late_reveal_timer == NULL) {
		view->txn.late_reveal_timer = wl_event_loop_add_timer(
			view->compositor->event_loop, handle_timeout, view);
	}
	if (view->txn.late_reveal_timer == NULL ||
		wl_event_source_timer_update(view->txn.late_reveal_timer,
			SWEETS_TXN_LATE_REVEAL_TIMEOUT_MS) < 0) {
		wlr_log(WLR_ERROR, "failed to arm late reveal timer");
		view->txn.late_reveal = false;
		return false;
	}
	return true;
}

void sweets_txn_late_reveal_finish(struct sweets_view *view) {
	settle(view, false);
}

void sweets_txn_late_reveal_cancel(struct sweets_view *view) {
	if (view->txn.late_reveal_timer != NULL) {
		wl_event_source_timer_update(view->txn.late_reveal_timer, -1);
	}
	view->txn.late_reveal = false;
}

void sweets_txn_late_reveal_forget(struct sweets_view *view) {
	view->txn.late_reveal = false;
	if (view->txn.late_reveal_timer != NULL) {
		wl_event_source_remove(view->txn.late_reveal_timer);
		view->txn.late_reveal_timer = NULL;
	}
}
