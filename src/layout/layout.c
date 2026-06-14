#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>

#include "sweets/border.h"
#include "sweets/config.h"
#include "sweets/layout.h"
#include "sweets/output.h"
#include "sweets/server.h"
#include "sweets/view.h"

// Place a tiled view inside the slot `geo` (which includes the border): inset
// the client by the border width, position the container, and wrap the border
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
}

// Master-stack tile of one output's active workspace within its box
static void arrange_output(
	struct sweets_server *server, struct sweets_output *output) {
	// Tile within the usable area (full box minus exclusive layer zones,
	// e.g. a panel), maintained by the layer-shell arrange pass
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
	int master_w = stack_count == 0
			       ? area.width - 2 * gap
			       : (area.width - 3 * gap) *
					 server->config->master_percent / 100;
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

void sweets_view_toggle_floating(struct sweets_view *view) {
	struct sweets_server *server = view->server;
	view->floating = !view->floating;

	if (view->floating && view->workspace != NULL) {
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

void sweets_view_float_in_place(struct sweets_view *view) {
	if (view->floating) {
		return;
	}
	view->floating = true;
	wlr_scene_node_raise_to_top(&view->scene_tree->node);
	sweets_layout_arrange(view->server);
}
