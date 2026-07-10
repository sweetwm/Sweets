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

static void view_box(struct sweets_view *view, struct wlr_box *box) {
	if (view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		box->width = geo.width;
		box->height = geo.height;
	} else {
		int border = sweets_border_width(view);
		box->width = view->tile_w + 2 * border;
		box->height = view->tile_h + 2 * border;
	}
	box->x = view->scene_tree->node.x;
	box->y = view->scene_tree->node.y;
}

// Center of a view's on-screen box in layout coords
static void view_center(struct sweets_view *view, int *cx, int *cy) {
	struct wlr_box box;
	view_box(view, &box);
	*cx = box.x + box.width / 2;
	*cy = box.y + box.height / 2;
}

static bool cross_overlap(
	const struct wlr_box *a, const struct wlr_box *b, int dx, int dy) {
	if (dx != 0) {
		return b->y < a->y + a->height && b->y + b->height > a->y;
	}
	return b->x < a->x + a->width && b->x + b->width > a->x;
}

static long leading_edge_gap(
	const struct wlr_box *cur, const struct wlr_box *box, int dx, int dy) {
	if (dx > 0) {
		return box->x - (cur->x + cur->width);
	}
	if (dx < 0) {
		return cur->x - (box->x + box->width);
	}
	if (dy > 0) {
		return box->y - (cur->y + cur->height);
	}
	return cur->y - (box->y + box->height);
}

struct sweets_view *sweets_directional_neighbor(struct sweets_workspace *ws,
	struct sweets_view *current, int dx, int dy, bool *aligned_out) {
	struct wlr_box cur;
	view_box(current, &cur);
	int cur_cx = cur.x + cur.width / 2;
	int cur_cy = cur.y + cur.height / 2;

	struct sweets_view *best = NULL;
	bool best_inline = false;
	long best_cost = 0;
	uint32_t best_stamp = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view == current || view->floating || view->minimized ||
			nav_occluded(view)) {
			continue;
		}
		struct wlr_box box;
		view_box(view, &box);
		int cx = box.x + box.width / 2;
		int cy = box.y + box.height / 2;
		long along =
			(long)(cx - cur_cx) * dx + (long)(cy - cur_cy) * dy;
		if (along <= 0) {
			continue;
		}
		bool inl = cross_overlap(&cur, &box, dx, dy);
		long cross = dx != 0 ? labs(cy - cur_cy) : labs(cx - cur_cx);
		long cost;
		if (inl) {
			long gap = leading_edge_gap(&cur, &box, dx, dy);
			cost = gap > 0 ? gap : 0;
		} else {
			cost = along + cross;
		}
		bool better;
		if (best == NULL) {
			better = true;
		} else if (inl != best_inline) {
			better = inl; // aligned beats off-axis outright
		} else if (cost != best_cost) {
			better = cost < best_cost;
		} else {
			better = view->focus_stamp > best_stamp;
		}
		if (better) {
			best = view;
			best_inline = inl;
			best_cost = cost;
			best_stamp = view->focus_stamp;
		}
	}
	if (aligned_out != NULL) {
		*aligned_out = best != NULL && best_inline;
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
