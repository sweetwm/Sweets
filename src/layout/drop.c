#include "layout/drop.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct wlr_box tiled_view_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = view->tile_w + 2 * border,
		.height = view->tile_h + 2 * border,
	};
}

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
