#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/layout.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/navigation/direction.h"
#include "shell/navigation/move.h"
#include "shell/view/resize_transaction.h"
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
		// The layout transaction reveals the swap in one frame
		sweets_layout_arrange(compositor);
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
