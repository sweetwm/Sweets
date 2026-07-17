#include "layout/placement/floating.h"

#include <limits.h>
#include <stdint.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "util/number.h"
#include "workspace/workspace.h"

// Center a w x h view within anchor, clamped to the output's bounds
static void place_centered(struct sweets_view *view,
	struct sweets_output *output, struct wlr_box anchor, int w, int h) {
	struct wlr_box area;
	wlr_output_layout_get_box(
		view->compositor->output_layout, output->wlr_output, &area);
	int x = anchor.x + (anchor.width - w) / 2;
	int y = anchor.y + (anchor.height - h) / 2;
	// Keep the view on its output even when the anchor sits near an edge
	if (x + w > area.x + area.width) {
		x = area.x + area.width - w;
	}
	if (y + h > area.y + area.height) {
		y = area.y + area.height - h;
	}
	if (x < area.x) {
		x = area.x;
	}
	if (y < area.y) {
		y = area.y;
	}
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	wlr_scene_node_raise_to_top(&view->scene_tree->node);
}

static int anchor_x(
	enum sweets_window_anchor a, struct wlr_box area, int w, int margin) {
	switch (a) {
	case SWEETS_ANCHOR_TOP_LEFT:
	case SWEETS_ANCHOR_LEFT:
	case SWEETS_ANCHOR_BOTTOM_LEFT:
		return area.x + margin;
	case SWEETS_ANCHOR_TOP_RIGHT:
	case SWEETS_ANCHOR_RIGHT:
	case SWEETS_ANCHOR_BOTTOM_RIGHT:
		return area.x + area.width - w - margin;
	default:
		return area.x + (area.width - w) / 2;
	}
}

static int anchor_y(
	enum sweets_window_anchor a, struct wlr_box area, int h, int margin) {
	switch (a) {
	case SWEETS_ANCHOR_TOP_LEFT:
	case SWEETS_ANCHOR_TOP:
	case SWEETS_ANCHOR_TOP_RIGHT:
		return area.y + margin;
	case SWEETS_ANCHOR_BOTTOM_LEFT:
	case SWEETS_ANCHOR_BOTTOM:
	case SWEETS_ANCHOR_BOTTOM_RIGHT:
		return area.y + area.height - h - margin;
	default:
		return area.y + (area.height - h) / 2;
	}
}

static int resolve_coord(double v, int origin, int extent) {
	double px = v <= 1.0 ? v * extent : v;
	int offset;
	if (!sweets_round_to_int(px, &offset)) {
		return origin;
	}
	int64_t resolved = (int64_t)origin + offset;
	if (resolved < INT_MIN) {
		return INT_MIN;
	}
	if (resolved > INT_MAX) {
		return INT_MAX;
	}
	return (int)resolved;
}

static void place_anchored(
	struct sweets_view *view, struct wlr_box area, int w, int h) {
	int margin = view->compositor->config->gap_outer;
	int x;
	int y;
	if (view->has_coords) {
		x = resolve_coord(view->coords_x, area.x, area.width);
		y = resolve_coord(view->coords_y, area.y, area.height);
	} else {
		x = anchor_x(view->anchor, area, w, margin);
		y = anchor_y(view->anchor, area, h, margin);
	}
	if (x + w > area.x + area.width) {
		x = area.x + area.width - w;
	}
	if (y + h > area.y + area.height) {
		y = area.y + area.height - h;
	}
	if (x < area.x) {
		x = area.x;
	}
	if (y < area.y) {
		y = area.y;
	}
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	wlr_scene_node_raise_to_top(&view->scene_tree->node);
}

void sweets_layout_center_floating_on(struct sweets_view *view,
	struct sweets_output *output, struct wlr_box anchor) {
	struct wlr_box area;
	wlr_output_layout_get_box(
		view->compositor->output_layout, output->wlr_output, &area);
	struct wlr_box geo = sweets_view_geometry(view);
	int w = geo.width > 0 ? geo.width : area.width / 2;
	int h = geo.height > 0 ? geo.height : area.height / 2;
	place_centered(view, output, anchor, w, h);
}

static void apply_floating_size(struct sweets_view *view, int w, int h) {
	struct sweets_output *output = view->workspace->output;
	struct wlr_box area;
	wlr_output_layout_get_box(
		view->compositor->output_layout, output->wlr_output, &area);
	// Keep the window within its output
	if (w > area.width) {
		w = area.width;
	}
	if (h > area.height) {
		h = area.height;
	}
	place_anchored(view, area, w, h);

	// xwayland needs the content origin; xdg ignores x/y
	int border = sweets_border_width(view);
	sweets_view_configure(
		view, (struct wlr_box){.x = view->scene_tree->node.x + border,
			      .y = view->scene_tree->node.y + border,
			      .width = w,
			      .height = h});
	sweets_border_set_content(view, w, h);
	view->saved_w = w;
	view->saved_h = h;
}

static int resolve_rule_dim(double value, int extent) {
	double px = value <= 1.0 ? value * extent : value;
	int rounded;
	if (!sweets_round_to_int(px, &rounded)) {
		return 1;
	}
	return rounded < 1 ? 1 : rounded;
}

void sweets_layout_apply_floating_rule_size(
	struct sweets_view *view, double w, double h) {
	struct wlr_box area;
	wlr_output_layout_get_box(view->compositor->output_layout,
		view->workspace->output->wlr_output, &area);
	apply_floating_size(view, resolve_rule_dim(w, area.width),
		resolve_rule_dim(h, area.height));
}

static void restore_floating_size(struct sweets_view *view) {
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x,
		.y = geo.y,
		.width = view->saved_w,
		.height = view->saved_h,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
	apply_floating_size(view, view->saved_w, view->saved_h);
}

void sweets_layout_center_floating(
	struct sweets_view *view, struct sweets_output *output) {
	struct wlr_box area;
	wlr_output_layout_get_box(
		view->compositor->output_layout, output->wlr_output, &area);
	struct wlr_box geo = sweets_view_geometry(view);
	int w = geo.width > 0 ? geo.width : area.width / 2;
	int h = geo.height > 0 ? geo.height : area.height / 2;
	place_anchored(view, area, w, h);
}

void sweets_view_toggle_floating(struct sweets_view *view) {
	if (view->workspace == NULL || view->mode != SWEETS_VIEW_NORMAL) {
		return;
	}
	sweets_ws_slide_prepare_view_mutation(view);
	struct sweets_compositor *compositor = view->compositor;
	bool to_floating = !view->floating;

	// A tabbed group is tiled-only; floating a member leaves the group
	if (to_floating) {
		sweets_group_remove(view);
	}

	// Remember the floating geometry before leaving
	if (view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		view->saved_x = view->scene_tree->node.x;
		view->saved_y = view->scene_tree->node.y;
		view->saved_w = geo.width;
		view->saved_h = geo.height;
	}

	if (to_floating) {
		sweets_view_snapshot_vacated_slot(view, view->workspace, false);
	}

	view->floating = !view->floating;

	wlr_scene_node_reparent(&view->scene_tree->node,
		view->floating ? sweets_workspace_float_tree(view->workspace)
			       : sweets_workspace_normal_tree(view->workspace));

	if (view->floating && view->workspace != NULL) {
		view->pending_dirty = false;
		sweets_border_set_focused(
			view, sweets_view_focused(compositor) == view);
		sweets_view_set_tiled(view, WLR_EDGE_TOP | WLR_EDGE_BOTTOM |
						    WLR_EDGE_LEFT |
						    WLR_EDGE_RIGHT);

		if (view->saved_w > 0 && view->saved_h > 0) {
			restore_floating_size(view);
		} else {
			wlr_scene_subsurface_tree_set_clip(
				&view->surface_tree->node, NULL);
			sweets_layout_center_floating(
				view, view->workspace->output);
		}
	} else {
		view->tile_w = 0;
		view->tile_h = 0;
	}

	sweets_layout_arrange(compositor);
	if (to_floating) {
		sweets_txn_forget_view(view);
	}

	sweets_close_snapshots_maybe_finish(compositor, view->workspace);
}
