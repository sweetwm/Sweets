#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/navigation/direction.h"
#include "shell/navigation/move.h"
#include "shell/view/resize_transaction.h"
#include "shell/view/transaction.h"
#include "shell/view/view.h"
#include "util/list.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

// Hand the window to the neighbor monitor's active workspace, landing it on the
// edge it entered from: positive travel enters the start edge (left/top) and
// becomes the front (master/top), negative travel lands at the back
static struct sweets_view *move_cross_monitor(
	struct sweets_compositor *compositor, struct sweets_view *view,
	struct sweets_output *from, int dx, int dy) {
	struct sweets_output *nout =
		sweets_output_in_direction(compositor, from, dx, dy);
	if (nout == NULL) {
		return NULL;
	}
	struct sweets_workspace *target =
		&nout->workspaces[nout->active_workspace];

	if (compositor->resize_workspace == view->workspace) {
		sweets_resize_transaction_cancel(compositor);
	}

	wl_list_remove(&view->link);
	if (dx > 0 || dy > 0) {
		wl_list_insert(&target->views, &view->link);
	} else {
		wl_list_insert(target->views.prev, &view->link);
	}
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	wlr_scene_node_set_enabled(&view->scene_tree->node, true);

	sweets_output_activate(compositor, nout);
	sweets_layout_arrange(compositor);
	return view;
}

// Whichever swapped view now sits nearer the list head takes the larger slot
// (master is first), so it is the one that has to grow
static struct sweets_view *grow_target(struct sweets_workspace *ws,
	struct sweets_view *a, struct sweets_view *b) {
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view == a) {
			return a;
		}
		if (view == b) {
			return b;
		}
	}
	return a;
}

// Reveal a swap in one frame. The window growing into the bigger slot becomes
// the reveal trigger (same staging spawn/restore use): its old buffer cannot
// fill the new slot, so the other windows hold their current geometry until its
// grown buffer lands, then everything swaps together. Without this a
// transparent window flashes empty in the slot it grows into and dark where the
// shrinking window briefly overlaps
static void swap_reveal_atomically(struct sweets_compositor *compositor,
	struct sweets_workspace *ws, struct sweets_view *a,
	struct sweets_view *b) {
	struct sweets_view *trigger = grow_target(ws, a, b);
	trigger->revealed = false;
	sweets_layout_arrange(compositor);
	// Same-size swap reveals immediately, so clip the staged siblings into
	// their slots in that frame, then arrange again to send their real
	// sizes
	if (trigger->revealed) {
		sweets_transaction_apply_staged_layout(trigger);
		sweets_layout_arrange(compositor);
	}
}

struct sweets_view *sweets_view_move_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: &output->workspaces[output->active_workspace];
	if (view->workspace != ws) {
		return NULL;
	}

	// Swap with the neighbor in this workspace; only cross at the edge
	struct sweets_view *neighbor =
		sweets_directional_neighbor(ws, view, dx, dy);
	if (neighbor != NULL) {
		sweets_list_swap(&view->link, &neighbor->link);
		swap_reveal_atomically(compositor, ws, view, neighbor);
		return view;
	}
	if (compositor->config->move_cross_monitor) {
		if (view->workspace->special) {
			return NULL;
		}
		return move_cross_monitor(compositor, view, output, dx, dy);
	}
	return NULL;
}
