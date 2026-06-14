#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "sweets/border.h"
#include "sweets/config.h"
#include "sweets/layout.h"
#include "sweets/output.h"
#include "sweets/server.h"
#include "sweets/view.h"
#include "sweets/workspace.h"

// Clamp the drag-adjusted master ratio so neither side can collapse
#define SWEETS_MASTER_MIN 10
#define SWEETS_MASTER_MAX 90

// Place a tiled view in slot `geo` (border-inclusive): inset the client by the
// border width and wrap the border
static void apply_geometry(struct sweets_server *server,
	struct sweets_view *view, struct wlr_box geo) {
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
	wlr_scene_node_set_position(&view->scene_tree->node, geo.x, geo.y);
	wlr_xdg_toplevel_set_size(view->xdg_toplevel, content_w, content_h);
	sweets_border_set_content(view, content_w, content_h);

	// set_size is async, clip the surface to its slot so an oversized
	struct wlr_box window = view->xdg_toplevel->base->geometry;
	struct wlr_box clip = {
		.x = window.x,
		.y = window.y,
		.width = content_w,
		.height = content_h,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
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
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		if (!view->floating) {
			count++;
		}
	}
	if (count == 0) {
		return;
	}

	int stack_count = count - 1;
	int master_w = stack_count == 0 ? area.width - 2 * gap
					: (area.width - 3 * gap) *
						  output->master_percent / 100;
	int stack_w = area.width - master_w - 3 * gap;

	int index = 0;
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
			if (stack_count <= 0) {
				continue;
			}
			int si = index - 1;
			int cell_h = (area.height - gap * (stack_count + 1)) /
				     stack_count;
			geo.x = area.x + master_w + 2 * gap;
			geo.y = area.y + gap + si * (cell_h + gap);
			geo.width = stack_w;
			geo.height = cell_h;
			// The last cell absorbs integer-division rounding.
			if (si == stack_count - 1) {
				geo.height =
					(area.y + area.height - gap) - geo.y;
			}
		}
		apply_geometry(server, view, geo);
		index++;
	}
}

void sweets_layout_arrange(struct sweets_server *server) {
	struct sweets_output *output;
	wl_list_for_each (output, &server->outputs, link) {
		arrange_output(server, output);
	}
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

int sweets_layout_master_percent(struct sweets_view *view) {
	if (view->workspace == NULL) {
		return 0;
	}
	return view->workspace->output->master_percent;
}

void sweets_layout_resize_split(
	struct sweets_view *view, uint32_t edges, int start_percent, int dx) {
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
	int percent = start_percent + dx * 100 / span;
	if (percent < SWEETS_MASTER_MIN) {
		percent = SWEETS_MASTER_MIN;
	}
	if (percent > SWEETS_MASTER_MAX) {
		percent = SWEETS_MASTER_MAX;
	}
	output->master_percent = percent;
	sweets_layout_arrange(view->server);
}

void sweets_view_toggle_floating(struct sweets_view *view) {
	struct sweets_server *server = view->server;
	view->floating = !view->floating;

	if (view->floating && view->workspace != NULL) {
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);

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
