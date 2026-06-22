#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "compositor.h"
#include "config/config.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "output.h"
#include "scene/border.h"
#include "shell/foreign_toplevel.h"
#include "shell/view.h"
#include "workspace/workspace.h"

// Clamp the drag-adjusted master ratio so neither side can collapse
#define SWEETS_MASTER_MIN 10
#define SWEETS_MASTER_MAX 90

// Smallest stack weight a window can be shrunk to during a vertical resize
#define SWEETS_STACK_MIN 0.1

// Outer box of the slot a tiled view currently occupies, in layout coords
static struct wlr_box tiled_view_box(struct sweets_view *view) {
	int border = view->compositor->config->border_width;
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

// Tiled insertion index for a drop at (x, y), counting tiled views in `ws`
// while skipping `dragged`: 0 is master, the tiled count is the stack tail.
// The master/stack divider comes from the layout geometry (not the dragged
// window's slot), so dragging the master itself can still target any stack row
static int drop_target_index(struct sweets_workspace *ws, double x, double y,
	double origin_x, double origin_y, struct sweets_view *dragged,
	float ratio) {
	struct sweets_output *output = ws->output;
	struct sweets_config *config = output->compositor->config;

	// `count` includes the dragged view: the drop targets the layout as if
	// it is reinserted (the N-window split). For count > 1 the master width
	// is independent of count, so this still matches the live drag reflow,
	// which tiles the other N-1 windows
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

	struct wlr_box area = output->usable_area;
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(config, (size_t)count);
	int master_w = sweets_layout_master_width(
		config, area.width, count, output->master_percent);
	double master_x = area.x + gaps.outer;
	double divider = master_x + master_w; // master/stack column boundary

	if (x < divider) {
		// Master column: keep master or push onto the stack top
		return drop_past(x, origin_x, master_x, master_w, ratio) ? 1
									 : 0;
	}

	// Stack column: insert by vertical position. Skip the first non-dragged
	// view (the current/future master, which owns index 0) and count the
	// remaining stack slots the drop lands past. A drag from within the
	// stack uses the configurable entry-edge ratio, a master or
	// cross-output drop has no vertical entry edge, so it places by slot
	// midpoint for direct "drop where you point" control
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

// Move `view` to tiled position `target` within `ws`; link order drives tiling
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

	// Land on the output under the drop point; off-screen drops stay put
	struct sweets_output *output = output_at_point(compositor, x, y);
	if (output == NULL) {
		output = view->workspace->output;
	}
	struct sweets_workspace *target =
		&output->workspaces[output->active_workspace];

	int index = drop_target_index(target, x, y, origin_x, origin_y, view,
		compositor->config->reorder_ratio);
	bool cross_output = view->workspace != target;

	reorder_to_index(target, view, index);
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	if (cross_output) {
		// Keep keyboard actions and new windows on the drop monitor
		sweets_output_activate(compositor, output);
	}
	sweets_layout_arrange(compositor);
}

void sweets_layout_rehome_floating(
	struct sweets_view *view, double x, double y) {
	if (!view->floating || view->workspace == NULL) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;

	// Off-screen drops keep the current home; otherwise follow the cursor
	struct sweets_output *output = output_at_point(compositor, x, y);
	if (output == NULL) {
		return;
	}
	struct sweets_workspace *target =
		&output->workspaces[output->active_workspace];
	if (view->workspace == target) {
		return;
	}

	// Re-home membership so it tracks the monitor it now sits on; keep the
	// dropped scene position. Order among floating views is layout-neutral
	wl_list_remove(&view->link);
	wl_list_insert(target->views.prev, &view->link);
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);
	// Keep keyboard actions and new windows on the drop monitor
	sweets_output_activate(compositor, output);
}

// Count tiled views and report the first tiled view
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
	return view->workspace->output->master_percent;
}

void sweets_layout_resize_split(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx) {
	if (view->floating || view->workspace == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	if (view->workspace != ws) {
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
	output->master_percent = percent;
	sweets_layout_arrange(view->compositor);
}

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges) {
	if (view->floating || view->workspace == NULL) {
		return NULL;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	if (view->workspace != ws) {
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
		&output->workspaces[output->active_workspace];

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

void sweets_layout_center_floating_on(struct sweets_view *view,
	struct sweets_output *output, struct wlr_box anchor) {
	struct wlr_box area;
	wlr_output_layout_get_box(
		view->compositor->output_layout, output->wlr_output, &area);
	struct wlr_box geo = sweets_view_geometry(view);
	int w = geo.width > 0 ? geo.width : area.width / 2;
	int h = geo.height > 0 ? geo.height : area.height / 2;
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

void sweets_layout_center_floating(
	struct sweets_view *view, struct sweets_output *output) {
	struct wlr_box area;
	wlr_output_layout_get_box(
		view->compositor->output_layout, output->wlr_output, &area);
	sweets_layout_center_floating_on(view, output, area);
}

void sweets_view_toggle_floating(struct sweets_view *view) {
	if (view->mode != SWEETS_VIEW_NORMAL) {
		return; // fullscreen/maximize own the scene parent; exit first
	}
	struct sweets_compositor *compositor = view->compositor;
	view->floating = !view->floating;

	wlr_scene_node_reparent(&view->scene_tree->node,
		view->floating ? compositor->float_tree
			       : compositor->normal_tree);

	if (view->floating && view->workspace != NULL) {
		// A deferred tiled resize no longer applies once floating
		view->pending_dirty = false;
		sweets_border_set_focused(
			view, sweets_view_focused(compositor) == view);
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);

		// Drop tiled edges so the client can pick its natural size
		// again
		sweets_view_set_tiled(view, WLR_EDGE_NONE);

		sweets_layout_center_floating(view, view->workspace->output);
	} else {
		// Re-entering tiling: the client shrank to its natural size
		// while floating (set_tiled NONE), so the cached slot size is
		// stale. Zero it so arrange re-sizes the client to fill the
		// slot instead of taking the immediate-reposition path and
		// leaving a small buffer in the corner
		view->tile_w = 0;
		view->tile_h = 0;
	}

	sweets_layout_arrange(compositor);
}
