#include "shell/view/transaction_pacing.h"

#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

bool sweets_txn_resize_origin_merge(
	bool prior_interactive_resize, bool interactive_resize) {
	return prior_interactive_resize || interactive_resize;
}

bool sweets_txn_release_resize_snapshot(
	bool content_ready, bool interactive_resize) {
	return !content_ready && interactive_resize;
}

bool sweets_txn_round_ready(struct sweets_compositor *compositor) {
	struct sweets_view *view;
	wl_list_for_each (view, &compositor->txn_views, txn_link) {
		if (view->txn_in_round && !view->txn_ready) {
			return false;
		}
	}
	return true;
}

bool sweets_txn_pace_output(struct sweets_output *output) {
	if (output == NULL || output->compositor == NULL) {
		return false;
	}

	bool waiting = false;
	struct sweets_view *view;
	wl_list_for_each (view, &output->compositor->txn_views, txn_link) {
		if (!view->txn_in_round || view->txn_ready ||
			!view->txn_configured || view->workspace == NULL ||
			view->workspace->output != output) {
			continue;
		}
		waiting = true;
		sweets_view_send_frame_done(view);
	}
	return waiting;
}
