#include "shell/navigation/move.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/seat/grab.h"
#include "layout/arrange/internal.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/navigation/direction.h"
#include "shell/view/display_mode.h"
#include "shell/view/view.h"
#include "util/list.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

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

	sweets_resize_grab_abort(compositor);

	sweets_layout_defer_departure(view, view->workspace);

	wl_list_remove(&view->link);
	if (dx > 0 || dy > 0) {
		wl_list_insert(&target->views, &view->link);
	} else {
		wl_list_insert(target->views.prev, &view->link);
	}
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	struct sweets_view *keep_focus =
		sweets_view_workspace_admit(target, view);

	sweets_output_activate(compositor, nout);
	sweets_layout_arrange(compositor);
	if (keep_focus != NULL) {
		sweets_view_focus(keep_focus);
	}
	return view;
}

static struct sweets_view *tab_order_neighbor(
	struct sweets_compositor *compositor, struct sweets_workspace *ws,
	struct sweets_view *view, bool forward) {
	struct sweets_view *prev = NULL;
	bool seen = false;
	struct sweets_view *iter;
	wl_list_for_each (iter, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, iter)) {
			continue;
		}
		if (iter == view) {
			if (!forward) {
				return prev;
			}
			seen = true;
			continue;
		}
		if (seen) {
			return iter;
		}
		prev = iter;
	}
	return NULL;
}

struct sweets_view *sweets_view_move_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->floating || view->workspace == NULL) {
		return NULL;
	}
	if (view->mode != SWEETS_VIEW_NORMAL) {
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

	// In monocle (a whole-workspace group) move reorders the tab strip
	bool monocle_group = view->group != NULL && view->group->implicit;
	struct sweets_view *neighbor =
		monocle_group ? tab_order_neighbor(
					compositor, ws, view, dx > 0 || dy > 0)
			      : sweets_directional_neighbor(ws, view, dx, dy);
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
