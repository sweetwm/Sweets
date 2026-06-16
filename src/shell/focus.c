#include <stdlib.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>

#include "compositor.h"
#include "config/config.h"
#include "output.h"
#include "shell/focus.h"
#include "shell/view.h"
#include "workspace/workspace.h"

// Center of a view's on-screen box in layout coords
static void view_center(struct sweets_view *view, int *cx, int *cy) {
	int w, h;
	if (view->floating) {
		struct wlr_box geo = view->xdg_toplevel->base->geometry;
		w = geo.width;
		h = geo.height;
	} else {
		int border = view->compositor->config->border_width;
		w = view->tile_w + 2 * border;
		h = view->tile_h + 2 * border;
	}
	*cx = view->scene_tree->node.x + w / 2;
	*cy = view->scene_tree->node.y + h / 2;
}

// Nearest tiled neighbor of `current` within its own workspace
static struct sweets_view *directional_target(struct sweets_workspace *ws,
	struct sweets_view *current, int dx, int dy) {
	int cur_cx, cur_cy;
	view_center(current, &cur_cx, &cur_cy);

	struct sweets_view *best = NULL;
	int best_along = 0;
	uint32_t best_stamp = 0;
	long best_cost = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view == current || view->floating) {
			continue;
		}
		int cx, cy;
		view_center(view, &cx, &cy);
		int along = (cx - cur_cx) * dx + (cy - cur_cy) * dy;
		if (along <= 0) {
			continue;
		}
		if (dx != 0) {
			if (best == NULL || along < best_along ||
				(along == best_along &&
					view->focus_stamp > best_stamp)) {
				best = view;
				best_along = along;
				best_stamp = view->focus_stamp;
			}
		} else {
			long cost = (long)along + labs(cx - cur_cx);
			if (best == NULL || cost < best_cost) {
				best = view;
				best_cost = cost;
			}
		}
	}
	return best;
}

// Adjacent output in direction (dx,dy): nearest one beside/above the source
// whose box overlaps on the perpendicular axis
static struct sweets_output *neighbor_output(
	struct sweets_compositor *compositor, struct sweets_output *from,
	int dx, int dy) {
	struct wlr_box cur;
	wlr_output_layout_get_box(
		compositor->output_layout, from->wlr_output, &cur);
	if (wlr_box_empty(&cur)) {
		return NULL;
	}
	int cur_cx = cur.x + cur.width / 2;
	int cur_cy = cur.y + cur.height / 2;

	struct sweets_output *best = NULL;
	long best_along = 0;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output == from) {
			continue;
		}
		struct wlr_box box;
		wlr_output_layout_get_box(
			compositor->output_layout, output->wlr_output, &box);
		if (wlr_box_empty(&box)) {
			continue;
		}
		int cx = box.x + box.width / 2;
		int cy = box.y + box.height / 2;
		long along =
			(long)(cx - cur_cx) * dx + (long)(cy - cur_cy) * dy;
		if (along <= 0) {
			continue;
		}
		bool overlap = dx != 0 ? box.y < cur.y + cur.height &&
						 box.y + box.height > cur.y
				       : box.x < cur.x + cur.width &&
						 box.x + box.width > cur.x;
		if (!overlap) {
			continue;
		}
		if (best == NULL || along < best_along) {
			best = output;
			best_along = along;
		}
	}
	return best;
}

// Depth into the monitor along the travel axis; smaller is nearer entry edge
static int entry_depth(struct sweets_view *view, int dx, int dy) {
	int cx, cy;
	view_center(view, &cx, &cy);
	return cx * dx + cy * dy;
}

// Tiled window nearest the entry edge, breaking ties toward the top/left
static struct sweets_view *entry_target(
	struct sweets_workspace *ws, int dx, int dy) {
	struct sweets_view *best = NULL;
	int best_depth = 0;
	int best_cross = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating) {
			continue;
		}
		int cx, cy;
		view_center(view, &cx, &cy);
		int depth = cx * dx + cy * dy;
		int cross = dx != 0 ? cy : cx;
		if (best == NULL || depth < best_depth ||
			(depth == best_depth && cross < best_cross)) {
			best = view;
			best_depth = depth;
			best_cross = cross;
		}
	}
	return best;
}

// True when no other tiled view sits closer to the entry edge than `view`
static bool is_frontier(
	struct sweets_view *view, struct sweets_workspace *ws, int dx, int dy) {
	int depth = entry_depth(view, dx, dy);
	struct sweets_view *other;
	wl_list_for_each (other, &ws->views, link) {
		if (other == view || other->floating) {
			continue;
		}
		if (entry_depth(other, dx, dy) < depth) {
			return false;
		}
	}
	return true;
}

// Restore the last-focused window on the neighbor when it is a sensible
// directional landing, otherwise pick the geometric entry target
static struct sweets_view *cross_monitor_landing(
	struct sweets_compositor *compositor, struct sweets_output *from,
	int dx, int dy) {
	struct sweets_output *nout = neighbor_output(compositor, from, dx, dy);
	if (nout == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws = &nout->workspaces[nout->active_workspace];
	struct sweets_view *mru = sweets_view_workspace_mru(ws, NULL);

	struct sweets_view *land;
	if (mru != NULL && (mru->floating || is_frontier(mru, ws, dx, dy))) {
		land = mru;
	} else {
		land = entry_target(ws, dx, dy);
		if (land == NULL) {
			land = mru; // workspace held only floating views
		}
	}
	if (land == NULL) {
		return NULL;
	}
	sweets_output_activate(compositor, nout);
	sweets_view_focus(land);
	return land;
}

struct sweets_view *sweets_view_focus_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	struct sweets_view *current = sweets_view_focused(compositor);

	// No reference window: fall back to the front of this workspace
	if (current == NULL) {
		if (!wl_list_empty(&ws->views)) {
			struct sweets_view *front =
				wl_container_of(ws->views.next, front, link);
			sweets_view_focus(front);
			return front;
		}
		return NULL;
	}

	struct sweets_view *best = directional_target(ws, current, dx, dy);
	if (best != NULL) {
		sweets_view_focus(best);
		return best;
	}
	if (compositor->config->focus_cross_monitor) {
		return cross_monitor_landing(compositor, output, dx, dy);
	}
	return NULL;
}
