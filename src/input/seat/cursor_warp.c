#include <limits.h>
#include <stdbool.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "input/seat/cursor_internal.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

struct visible_bounds {
	struct sweets_view *view;
	bool found;
	int min_x, min_y;
	int max_x, max_y;
};

static struct sweets_view *node_view(struct wlr_scene_node *node) {
	for (struct wlr_scene_tree *tree = node->parent; tree != NULL;
		tree = tree->node.parent) {
		if (tree->node.data != NULL) {
			return tree->node.data;
		}
	}
	return NULL;
}

static void collect_visible_bounds(
	struct wlr_scene_buffer *buffer, int sx, int sy, void *data) {
	(void)sx;
	(void)sy;
	struct visible_bounds *bounds = data;
	if (node_view(&buffer->node) != bounds->view) {
		return;
	}
	struct wlr_scene_surface *scene_surface =
		wlr_scene_surface_try_from_buffer(buffer);
	if (scene_surface == NULL || scene_surface->surface == NULL) {
		return;
	}
	int width = buffer->dst_width > 0
			    ? buffer->dst_width
			    : scene_surface->surface->current.width;
	int height = buffer->dst_height > 0
			     ? buffer->dst_height
			     : scene_surface->surface->current.height;
	if (width <= 0 || height <= 0) {
		return;
	}
	int lx, ly;
	if (!wlr_scene_node_coords(&buffer->node, &lx, &ly)) {
		return;
	}
	if (!bounds->found) {
		bounds->min_x = lx;
		bounds->min_y = ly;
		bounds->max_x = lx + width;
		bounds->max_y = ly + height;
		bounds->found = true;
		return;
	}
	if (lx < bounds->min_x) {
		bounds->min_x = lx;
	}
	if (ly < bounds->min_y) {
		bounds->min_y = ly;
	}
	if (lx + width > bounds->max_x) {
		bounds->max_x = lx + width;
	}
	if (ly + height > bounds->max_y) {
		bounds->max_y = ly + height;
	}
}

void sweets_cursor_warp_to_output_center(
	struct sweets_seat *seat, struct sweets_output *output) {
	if (seat == NULL || seat->cursor == NULL || output == NULL) {
		return;
	}
	struct wlr_box box;
	wlr_output_layout_get_box(
		seat->compositor->output_layout, output->wlr_output, &box);
	if (box.width <= 0 || box.height <= 0) {
		return;
	}
	double x = box.x + box.width / 2.0;
	double y = box.y + box.height / 2.0;
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	sweets_cursor_settle_after_warp(seat);
}

static bool view_effective_box(struct sweets_view *view, struct wlr_box *box) {
	int x = view->scene_tree->node.x;
	int y = view->scene_tree->node.y;
	if (view->slide_animating) {
		x = view->slide_base_x;
		y = view->slide_base_y;
	}
	int width;
	int height;
	if (view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		width = geo.width;
		height = geo.height;
	} else {
		int border = sweets_border_width(view);
		if (view->pending_dirty || view->txn_member) {
			x = view->pending_x;
			y = view->pending_y;
			width = view->pending_w + 2 * border;
			height = view->pending_h + 2 * border;
		} else {
			width = view->tile_w + 2 * border;
			height = view->tile_h + 2 * border;
		}
	}
	if (width <= 0 || height <= 0) {
		return false;
	}
	box->x = x;
	box->y = y;
	box->width = width;
	box->height = height;
	return true;
}

void sweets_cursor_warp_to_view_center(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}
	if (!wlr_cursor_warp(seat->cursor, NULL, box.x + box.width / 2.0,
		    box.y + box.height / 2.0)) {
		return;
	}
	sweets_cursor_settle_after_warp(seat);
}

bool sweets_cursor_view_offset(struct sweets_seat *seat,
	struct sweets_view *view, double *dx, double *dy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL) {
		return false;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		return false;
	}
	double rx = seat->cursor->x - box.x;
	double ry = seat->cursor->y - box.y;
	// Only meaningful when the pointer is actually over the view
	if (rx < 0 || ry < 0 || rx >= box.width || ry >= box.height) {
		return false;
	}
	*dx = rx;
	*dy = ry;
	return true;
}

void sweets_cursor_warp_to_view_offset(struct sweets_seat *seat,
	struct sweets_view *view, double dx, double dy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}
	// Clamp into the view in case it changed size while hidden
	double x = box.x + dx;
	double y = box.y + dy;
	double max_x = box.x + box.width - 1;
	double max_y = box.y + box.height - 1;
	x = x < box.x ? box.x : (x > max_x ? max_x : x);
	y = y < box.y ? box.y : (y > max_y ? max_y : y);
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	sweets_cursor_settle_after_warp(seat);
}

bool sweets_cursor_view_fraction(struct sweets_seat *seat,
	struct sweets_view *view, double *fx, double *fy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL) {
		return false;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		return false;
	}
	double rx = seat->cursor->x - box.x;
	double ry = seat->cursor->y - box.y;
	// Only meaningful when the pointer is actually over the view
	if (rx < 0 || ry < 0 || rx >= box.width || ry >= box.height) {
		return false;
	}
	*fx = rx / box.width;
	*fy = ry / box.height;
	return true;
}

void sweets_cursor_warp_to_view_fraction(struct sweets_seat *seat,
	struct sweets_view *view, double fx, double fy) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}
	struct wlr_box box;
	if (!view_effective_box(view, &box)) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}
	// Map the fraction onto the new box, then clamp inside it
	double x = box.x + fx * box.width;
	double y = box.y + fy * box.height;
	double max_x = box.x + box.width - 1;
	double max_y = box.y + box.height - 1;
	x = x < box.x ? box.x : (x > max_x ? max_x : x);
	y = y < box.y ? box.y : (y > max_y ? max_y : y);
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	sweets_cursor_settle_after_warp(seat);
}

void sweets_cursor_warp_to_view_visible_center(
	struct sweets_seat *seat, struct sweets_view *view) {
	if (seat == NULL || seat->cursor == NULL || view == NULL ||
		view->workspace == NULL) {
		return;
	}

	struct visible_bounds bounds = {
		.view = view,
		.min_x = INT_MAX,
		.min_y = INT_MAX,
		.max_x = INT_MIN,
		.max_y = INT_MIN,
	};
	wlr_scene_node_for_each_buffer(
		&view->surface_tree->node, collect_visible_bounds, &bounds);
	if (!bounds.found || bounds.max_x <= bounds.min_x ||
		bounds.max_y <= bounds.min_y) {
		sweets_cursor_warp_to_output_center(
			seat, view->workspace->output);
		return;
	}

	double x = bounds.min_x + (bounds.max_x - bounds.min_x) / 2.0;
	double y = bounds.min_y + (bounds.max_y - bounds.min_y) / 2.0;
	double sx, sy;
	struct wlr_surface *surface = NULL;
	if (sweets_view_at(seat->compositor, x, y, &surface, &sx, &sy) !=
		view) {
		return;
	}
	if (!wlr_cursor_warp(seat->cursor, NULL, x, y)) {
		return;
	}
	sweets_cursor_settle_after_warp(seat);
}
