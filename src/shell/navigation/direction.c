#include <stdlib.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/navigation/direction.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

// Occluded windows (deck stack behind the top, inactive tabs, monocle)
static bool nav_occluded(struct sweets_view *view) {
	return !view->scene_tree->node.enabled;
}

// Center of a view's on-screen box in layout coords
static void view_center(struct sweets_view *view, int *cx, int *cy) {
	int w, h;
	if (view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		w = geo.width;
		h = geo.height;
	} else {
		int border = sweets_border_width(view);
		w = view->tile_w + 2 * border;
		h = view->tile_h + 2 * border;
	}
	*cx = view->scene_tree->node.x + w / 2;
	*cy = view->scene_tree->node.y + h / 2;
}

static long direction_cost(
	int cur_cx, int cur_cy, int cx, int cy, int dx, int dy) {
	int along = (cx - cur_cx) * dx + (cy - cur_cy) * dy;
	if (along <= 0) {
		return -1;
	}
	long cross = dx != 0 ? labs(cy - cur_cy) : labs(cx - cur_cx);
	return (long)along + cross;
}

struct sweets_view *sweets_directional_neighbor(struct sweets_workspace *ws,
	struct sweets_view *current, int dx, int dy) {
	int cur_cx, cur_cy;
	view_center(current, &cur_cx, &cur_cy);

	struct sweets_view *best = NULL;
	long best_cost = 0;
	uint32_t best_stamp = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view == current || view->floating || view->minimized ||
			nav_occluded(view)) {
			continue;
		}
		int cx, cy;
		view_center(view, &cx, &cy);
		long cost = direction_cost(cur_cx, cur_cy, cx, cy, dx, dy);
		if (cost < 0) {
			continue;
		}
		if (best == NULL || cost < best_cost ||
			(cost == best_cost && view->focus_stamp > best_stamp)) {
			best = view;
			best_cost = cost;
			best_stamp = view->focus_stamp;
		}
	}
	return best;
}

struct sweets_output *sweets_output_in_direction(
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

struct sweets_view *sweets_entry_target(
	struct sweets_workspace *ws, int dx, int dy) {
	struct sweets_view *best = NULL;
	int best_depth = 0;
	int best_cross = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating || view->minimized || nav_occluded(view)) {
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

bool sweets_is_frontier(
	struct sweets_view *view, struct sweets_workspace *ws, int dx, int dy) {
	int depth = entry_depth(view, dx, dy);
	struct sweets_view *other;
	wl_list_for_each (other, &ws->views, link) {
		if (other == view || other->floating || other->minimized ||
			nav_occluded(other)) {
			continue;
		}
		if (entry_depth(other, dx, dy) < depth) {
			return false;
		}
	}
	return true;
}
