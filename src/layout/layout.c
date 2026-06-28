#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/close.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

// Clamp the drag-adjusted master ratio so neither side can collapse
#define SWEETS_MASTER_MIN 10
#define SWEETS_MASTER_MAX 90

// Smallest stack weight a window can be shrunk to during a vertical resize
#define SWEETS_STACK_MIN 0.1

// Outer box of the slot a tiled view currently occupies, in layout coords
static struct wlr_box tiled_view_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = view->tile_w + 2 * border,
		.height = view->tile_h + 2 * border,
	};
}

// Output whose layout box contains (x, y), or NULL when off every output
static struct sweets_output *output_at_point(
	struct sweets_compositor *compositor, double x, double y) {
	struct wlr_output *at =
		wlr_output_layout_output_at(compositor->output_layout, x, y);
	if (at == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output->wlr_output == at) {
			return output;
		}
	}
	return NULL;
}

// Whether a drop at `pos` lands past `slot` along one axis
static bool drop_past(
	double pos, double origin, double start, double length, float ratio) {
	bool from_low = origin < start + length / 2.0;
	double boundary = from_low ? start + (double)ratio * length
				   : start + (1.0 - (double)ratio) * length;
	return pos > boundary;
}

static int drop_target_index(struct sweets_workspace *ws, double x, double y,
	double origin_x, double origin_y, struct sweets_view *dragged,
	float ratio) {
	struct sweets_output *output = ws->output;
	struct sweets_config *config = output->compositor->config;

	int count = 0;
	int others = 0; // non-dragged tiled views
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating) {
			continue;
		}
		count++;
		if (view != dragged) {
			others++;
		}
	}
	if (others == 0) {
		return 0; // empty target: the drop becomes the only window
	}

	// TODO: drop hit-testing assumes left master; make orientation-aware
	struct wlr_box area = output->usable_area;
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(config, (size_t)count);
	int master_w = sweets_layout_master_extent(
		config, area.width, count, sweets_workspace_master_percent(ws));
	double master_x = area.x + gaps.outer;
	double divider = master_x + master_w; // master/stack column boundary

	if (x < divider) {
		// Master column: keep master or push onto the stack top
		return drop_past(x, origin_x, master_x, master_w, ratio) ? 1
									 : 0;
	}

	bool from_stack = origin_x >= divider;
	int past = 0;
	bool first = true;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating || view == dragged) {
			continue;
		}
		if (first) {
			first = false;
			continue;
		}
		struct wlr_box box = tiled_view_box(view);
		bool below = from_stack ? drop_past(y, origin_y, box.y,
						  box.height, ratio)
					: y > box.y + box.height / 2.0;
		if (below) {
			past++;
		}
	}
	return 1 + past; // index 0 is the master; the stack starts at 1
}

static void reorder_to_index(
	struct sweets_workspace *ws, struct sweets_view *view, int target) {
	wl_list_remove(&view->link);
	int index = 0;
	struct sweets_view *cur;
	wl_list_for_each (cur, &ws->views, link) {
		if (cur->floating) {
			continue;
		}
		if (index == target) {
			wl_list_insert(cur->link.prev, &view->link);
			return;
		}
		index++;
	}
	wl_list_insert(ws->views.prev, &view->link);
}

void sweets_layout_drop_view(struct sweets_view *view, double x, double y,
	double origin_x, double origin_y) {
	if (view->floating || view->workspace == NULL) {
		return; // floating keeps its dropped position
	}
	struct sweets_compositor *compositor = view->compositor;

	struct sweets_output *output = output_at_point(compositor, x, y);
	if (output == NULL) {
		output = view->workspace->output;
	}
	struct sweets_workspace *target =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);

	int index = drop_target_index(target, x, y, origin_x, origin_y, view,
		compositor->config->reorder_ratio);
	bool cross_output = view->workspace != target;

	reorder_to_index(target, view, index);
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	if (cross_output) {
		sweets_output_activate(compositor, output);
	}
	sweets_layout_arrange(compositor);
}

void sweets_layout_rehome_floating(
	struct sweets_view *view, double x, double y) {
	if (!view->floating || view->workspace == NULL) {
		return;
	}
	if (view->workspace->special) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;

	struct sweets_output *output = output_at_point(compositor, x, y);
	if (output == NULL) {
		return;
	}
	struct sweets_workspace *target =
		&output->workspaces[output->active_workspace];
	if (view->workspace == target) {
		return;
	}

	wl_list_remove(&view->link);
	wl_list_insert(target->views.prev, &view->link);
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	sweets_output_activate(compositor, output);
}

static int tiled_views(
	struct sweets_workspace *ws, struct sweets_view **master_out) {
	int n = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating) {
			continue;
		}
		if (n == 0) {
			*master_out = view;
		}
		n++;
	}
	return n;
}

double sweets_layout_master_percent(struct sweets_view *view) {
	if (view->workspace == NULL) {
		return 0.0;
	}
	return sweets_workspace_master_percent(view->workspace);
}

// TODO: pointer split drag assumes left master; make orientation-aware
void sweets_layout_resize_split(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx) {
	if (view->floating || view->workspace == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_TILE) {
		return;
	}

	struct sweets_view *master = NULL;
	if (tiled_views(ws, &master) < 2) {
		return; // no master/stack boundary to drag
	}

	// Boundary-facing edges move the split
	if (view == master) {
		if (!(edges & WLR_EDGE_RIGHT)) {
			return;
		}
	} else if (!(edges & WLR_EDGE_LEFT)) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(view->compositor->config, 2);
	int span = output->usable_area.width - 2 * gaps.outer - gaps.inner;
	if (span < 1) {
		return;
	}

	// Move relative to the grab-start split
	// Sub-percent resolution keeps the drag smooth
	double percent = start_percent + (double)dx * 100.0 / span;
	if (percent < SWEETS_MASTER_MIN) {
		percent = SWEETS_MASTER_MIN;
	}
	if (percent > SWEETS_MASTER_MAX) {
		percent = SWEETS_MASTER_MAX;
	}
	sweets_workspace_set_master_percent(ws, percent);
	sweets_layout_arrange(view->compositor);
}

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);
	if (view->workspace != ws || ws->layout != SWEETS_LAYOUT_TILE) {
		return NULL;
	}

	bool want_above = edges & WLR_EDGE_TOP;
	struct sweets_view *prev = NULL; // previous non-floating view
	int index = 0;			 // position among non-floating views
	bool seen = false;
	struct sweets_view *cur;
	wl_list_for_each (cur, &ws->views, link) {
		if (cur->floating) {
			continue;
		}
		if (seen) {
			return cur; // first stack window below `view`
		}
		if (cur == view) {
			if (want_above) {
				// Only stack windows have an above stack
				// neighbor
				return index >= 2 ? prev : NULL;
			}
			if (index < 1) {
				return NULL; // master has no stack pair
			}
			seen = true;
			continue;
		}
		prev = cur;
		index++;
	}
	return NULL; // no window below
}

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dy) {
	struct sweets_view *neighbor =
		sweets_layout_stack_neighbor(view, edges);
	if (neighbor == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: sweets_output_active_workspace(output);

	int count = 0;
	double stack_weight = 0.0;
	struct sweets_view *v;
	wl_list_for_each (v, &ws->views, link) {
		if (v->floating) {
			continue;
		}
		if (count > 0) {
			stack_weight += v->stack_weight;
		}
		count++;
	}
	int stack_count = count - 1;
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(view->compositor->config, (size_t)count);
	int stack_h = output->usable_area.height - 2 * gaps.outer -
		      gaps.inner * (stack_count - 1);
	if (stack_h < 1 || stack_weight <= 0.0) {
		return;
	}

	double dw = (double)dy * stack_weight / stack_h;
	if (edges & WLR_EDGE_TOP) {
		dw = -dw;
	}
	double pair = start_self + start_other;
	double self_w = start_self + dw;
	if (self_w < SWEETS_STACK_MIN) {
		self_w = SWEETS_STACK_MIN;
	}
	if (self_w > pair - SWEETS_STACK_MIN) {
		self_w = pair - SWEETS_STACK_MIN;
	}
	view->stack_weight = self_w;
	neighbor->stack_weight = pair - self_w;
	sweets_layout_arrange(view->compositor);
}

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

// Resolve a coordinate: > 1 is pixels from the area origin, 0 <= v <= 1 is a
// fraction of `extent`
static int resolve_coord(double v, int origin, int extent) {
	double px = v <= 1.0 ? v * extent : v;
	return origin + (int)(px + 0.5);
}

// Place a w x h view at its rule position (explicit coords or anchor) within
// `area`, clamped to it. CENTER anchor (the default) matches plain centering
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

// Resolve a rule size dimension: > 1 is pixels, 0 < v <= 1 is a fraction of
// `extent`. Never smaller than 1px
static int resolve_rule_dim(double value, int extent) {
	double px = value <= 1.0 ? value * extent : value;
	int rounded = (int)(px + 0.5);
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
	struct sweets_compositor *compositor = view->compositor;
	bool to_floating = !view->floating;

	// Remember the floating geometry before leaving
	if (view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		view->saved_x = view->scene_tree->node.x;
		view->saved_y = view->scene_tree->node.y;
		view->saved_w = geo.width;
		view->saved_h = geo.height;
	}

	if (to_floating) {
		sweets_view_snapshot_vacated_slot(view, view->workspace);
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
