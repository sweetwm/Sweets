#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "sweets/border.h"
#include "sweets/close.h"
#include "sweets/config.h"
#include "sweets/grab.h"
#include "sweets/input.h"
#include "sweets/layout.h"
#include "sweets/list.h"
#include "sweets/output.h"
#include "sweets/resize_transaction.h"
#include "sweets/server.h"
#include "sweets/trace.h"
#include "sweets/view.h"
#include "sweets/workspace.h"

// Clamp the drag-adjusted master ratio so neither side can collapse
#define SWEETS_MASTER_MIN 10
#define SWEETS_MASTER_MAX 90

// Smallest stack weight a window can be shrunk to during a vertical resize
#define SWEETS_STACK_MIN 0.1

static void apply_scene_geometry(struct sweets_view *view, int x, int y,
	int content_w, int content_h, bool update_size, bool reveal) {
	if (update_size) {
		view->tile_w = content_w;
		view->tile_h = content_h;
	}
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	sweets_border_set_content(view, content_w, content_h);

	// Clip the surface to its slot so an oversized buffer can't overflow
	struct wlr_box window = view->xdg_toplevel->base->geometry;
	struct wlr_box clip = {
		.x = window.x,
		.y = window.y,
		.width = content_w,
		.height = content_h,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);

	if (!sweets_close_snapshots_active(view->server, view->workspace)) {
		sweets_border_set_focused(
			view, sweets_view_focused(view->server) == view);
	}

	if (reveal && !view->revealed) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
		view->revealed = true;
	}
}

void sweets_layout_commit_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h) {
	apply_scene_geometry(view, x, y, content_w, content_h, true, true);
}

void sweets_layout_stage_geometry(
	struct sweets_view *view, int x, int y, int content_w, int content_h) {
	apply_scene_geometry(view, x, y, content_w, content_h, false, false);
}

// Place a tiled view in slot
static void apply_geometry(struct sweets_server *server,
	struct sweets_view *view, struct wlr_box geo, bool defer_visible) {
	int border = server->config->border_width;
	int min = 2 * border + 1;
	if (geo.width < min) {
		geo.width = min;
	}
	if (geo.height < min) {
		geo.height = min;
	}
	int content_w = geo.width - 2 * border;
	int content_h = geo.height - 2 * border;

	if (defer_visible && view->revealed) {
		view->pending_dirty = false;
		view->staged_x = geo.x;
		view->staged_y = geo.y;
		view->staged_w = content_w;
		view->staged_h = content_h;
		view->staged_dirty = true;
		sweets_trace_reveal(
			"view=%p defer-visible-layout pos=%d,%d size=%dx%d",
			(void *)view, geo.x, geo.y, content_w, content_h);
		return;
	}

	// Tiled edges tell terminals (foot) their size is externally fixed, so
	// they fill the slot exactly instead of rounding to whole cells
	uint32_t tiled =
		WLR_EDGE_TOP | WLR_EDGE_BOTTOM | WLR_EDGE_LEFT | WLR_EDGE_RIGHT;
	if (view->xdg_toplevel->scheduled.tiled != tiled) {
		wlr_xdg_toplevel_set_tiled(view->xdg_toplevel, tiled);
	}
	view->staged_dirty = false;

	if (server->seat->grab.mode == SWEETS_GRAB_RESIZE && !view->floating) {
		sweets_resize_transaction_stage(
			view, geo.x, geo.y, content_w, content_h);
		return;
	}

	if (content_w == view->tile_w && content_h == view->tile_h) {
		// Same size: just reposition, no buffer to wait for
		sweets_trace_reveal(
			"view=%p layout-immediate pos=%d,%d size=%dx%d "
			"revealed=%d",
			(void *)view, geo.x, geo.y, content_w, content_h,
			view->revealed);
		view->pending_dirty = false;
		sweets_layout_commit_geometry(
			view, geo.x, geo.y, content_w, content_h);
		return;
	}

	uint32_t serial = wlr_xdg_toplevel_set_size(
		view->xdg_toplevel, content_w, content_h);
	sweets_trace_reveal("view=%p configure serial=%u pos=%d,%d size=%dx%d "
			    "old=%dx%d revealed=%d",
		(void *)view, serial, geo.x, geo.y, content_w, content_h,
		view->tile_w, view->tile_h, view->revealed);

	// Discrete relayout (open/close/workspace)
	view->pending_x = geo.x;
	view->pending_y = geo.y;
	view->pending_w = content_w;
	view->pending_h = content_h;
	view->pending_dirty = true;
	sweets_trace_reveal("view=%p pending-slot pos=%d,%d size=%dx%d",
		(void *)view, geo.x, geo.y, content_w, content_h);
}

// Master-stack tile of one output's active workspace within its box
static void arrange_output(
	struct sweets_server *server, struct sweets_output *output) {
	// Tile within usable_area (full box minus exclusive layer zones)
	struct wlr_box area = output->usable_area;
	if (area.width <= 0 || area.height <= 0) {
		return;
	}

	struct wl_list *views =
		&output->workspaces[output->active_workspace].views;
	const int gap = server->config->gaps;
	int count = 0;
	double stack_weight = 0.0;
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (view->floating) {
			continue;
		}
		if (count > 0) {
			stack_weight += view->stack_weight; // master is count 0
		}
		count++;
	}
	if (count == 0) {
		return;
	}

	int stack_count = count - 1;
	int master_w = stack_count == 0
			       ? area.width - 2 * gap
			       : (int)((area.width - 3 * gap) *
					 output->master_percent / 100.0);
	int stack_w = area.width - master_w - 3 * gap;
	int stack_h = area.height - gap * (stack_count + 1);

	int index = 0;
	int stack_y = area.y + gap;
	bool defer_visible = false;
	wl_list_for_each (view, views, link) {
		if (!view->floating && !view->revealed) {
			defer_visible = true;
			break;
		}
	}

	wl_list_for_each (view, views, link) {
		if (view->floating) {
			continue;
		}
		struct wlr_box geo;
		if (index == 0) {
			geo.x = area.x + gap;
			geo.y = area.y + gap;
			geo.width = master_w;
			geo.height = area.height - 2 * gap;
		} else {
			int si = index - 1;
			geo.x = area.x + master_w + 2 * gap;
			geo.y = stack_y;
			geo.width = stack_w;

			if (si == stack_count - 1) {
				geo.height =
					(area.y + area.height - gap) - stack_y;
			} else {
				geo.height = (int)((double)stack_h *
						   view->stack_weight /
						   stack_weight);
			}
			stack_y += geo.height + gap;
		}
		apply_geometry(server, view, geo, defer_visible);
		index++;
	}
	if (server->seat->grab.mode == SWEETS_GRAB_RESIZE) {
		sweets_resize_transaction_commit(
			server, &output->workspaces[output->active_workspace]);
	}
}

void sweets_layout_arrange(struct sweets_server *server) {
	struct sweets_output *output;
	wl_list_for_each (output, &server->outputs, link) {
		arrange_output(server, output);
	}
}

// Outer box of the slot a tiled view currently occupies, in layout coords
static struct wlr_box tiled_view_box(struct sweets_view *view) {
	int border = view->server->config->border_width;
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = view->tile_w + 2 * border,
		.height = view->tile_h + 2 * border,
	};
}

// Tiled view whose slot contains (x, y), skipping `except`. NULL if none
static struct sweets_view *tiled_view_at(struct sweets_workspace *ws, double x,
	double y, struct sweets_view *except) {
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->floating || view == except) {
			continue;
		}
		struct wlr_box box = tiled_view_box(view);
		if (x >= box.x && x < box.x + box.width && y >= box.y &&
			y < box.y + box.height) {
			return view;
		}
	}
	return NULL;
}

void sweets_layout_drop_view(struct sweets_view *view, double x, double y) {
	if (view->floating || view->workspace == NULL) {
		return; // floating keeps its dropped position
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	if (view->workspace == ws) {
		struct sweets_view *target = tiled_view_at(ws, x, y, view);
		if (target != NULL) {
			sweets_list_swap(&view->link, &target->link);
		}
	}
	// Re-tile whether or not we reordered: a no-hit drop snaps back
	sweets_layout_arrange(view->server);
}

// Count tiled views and report the master (first tiled) via *master_out.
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

	// Only the boundary-facing edge controls the split: the master's right
	// edge or a stack window's left edge. Both grow the master as dx grows.
	if (view == master) {
		if (!(edges & WLR_EDGE_RIGHT)) {
			return;
		}
	} else if (!(edges & WLR_EDGE_LEFT)) {
		return;
	}

	int span = output->usable_area.width - 3 * view->server->config->gaps;
	if (span < 1) {
		return;
	}

	// Anchor at the grab-start split and shift by the cursor delta, so the
	// boundary moves relative to where the drag began (no initial jump).
	// Sub-percent resolution keeps the drag smooth
	double percent = start_percent + (double)dx * 100.0 / span;
	if (percent < SWEETS_MASTER_MIN) {
		percent = SWEETS_MASTER_MIN;
	}
	if (percent > SWEETS_MASTER_MAX) {
		percent = SWEETS_MASTER_MAX;
	}
	output->master_percent = percent;
	sweets_layout_arrange(view->server);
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
				// Above neighbor must be a stack window, i.e.
				// `view` sits at index >= 2 (its predecessor is
				// not master).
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
	int stack_h = output->usable_area.height -
		      view->server->config->gaps * (stack_count + 1);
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
	sweets_layout_arrange(view->server);
}

void sweets_view_toggle_floating(struct sweets_view *view) {
	struct sweets_server *server = view->server;
	view->floating = !view->floating;

	if (view->floating && view->workspace != NULL) {
		// A deferred tiled resize no longer applies once floating
		view->pending_dirty = false;
		sweets_border_set_focused(
			view, sweets_view_focused(server) == view);
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);

		// Drop tiled edges so the client can pick its natural size
		// again
		if (view->xdg_toplevel->scheduled.tiled != WLR_EDGE_NONE) {
			wlr_xdg_toplevel_set_tiled(
				view->xdg_toplevel, WLR_EDGE_NONE);
		}

		struct wlr_box area;
		wlr_output_layout_get_box(server->output_layout,
			view->workspace->output->wlr_output, &area);
		struct wlr_box geo = view->xdg_toplevel->base->geometry;
		int w = geo.width > 0 ? geo.width : area.width / 2;
		int h = geo.height > 0 ? geo.height : area.height / 2;
		int x = area.x + (area.width - w) / 2;
		int y = area.y + (area.height - h) / 2;
		wlr_scene_node_set_position(&view->scene_tree->node, x, y);
		wlr_scene_node_raise_to_top(&view->scene_tree->node);
	}

	sweets_layout_arrange(server);
}
