#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "anim/layout_morph.h"
#include "anim/window_open.h"
#include "anim/workspace_slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/seat/grab.h"
#include "ipc/event.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "layout/tiles/centered_master.h"
#include "layout/tiles/columns.h"
#include "layout/tiles/deck.h"
#include "layout/tiles/dwindle.h"
#include "layout/tiles/grid.h"
#include "layout/tiles/monocle.h"
#include "layout/tiles/tile.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/tabbar.h"
#include "shell/view/close.h"
#include "shell/view/transaction_engine.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static void apply_scene_geometry(struct sweets_view *view, int x, int y,
	int content_w, int content_h, bool update_size, bool reveal) {
	if (update_size) {
		view->tile_w = content_w;
		view->tile_h = content_h;
	}
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	sweets_border_set_content(view, content_w, content_h);

	// Keep oversized client buffers inside their assigned slot
	struct wlr_box window = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = window.x,
		.y = window.y,
		.width = content_w,
		.height = content_h,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);

	if (!sweets_close_snapshots_active(view->compositor, view->workspace)) {
		sweets_border_set_focused(
			view, sweets_view_focused(view->compositor) == view);
	}

	if (reveal && !view->revealed) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
		view->revealed = true;
		sweets_view_sync_focus_borders(view->workspace);
		sweets_anim_open_begin(view);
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

void sweets_arrange_apply_geometry(struct sweets_compositor *compositor,
	struct sweets_view *view, struct wlr_box geo) {

	int border = sweets_border_width(view);
	int min = 2 * border + 1;
	if (geo.width < min) {
		geo.width = min;
	}
	if (geo.height < min) {
		geo.height = min;
	}
	int content_w = geo.width - 2 * border;
	int content_h = geo.height - 2 * border;

	if (view->type == SWEETS_VIEW_XWAYLAND) {
		sweets_view_set_tiled(view, WLR_EDGE_TOP | WLR_EDGE_BOTTOM |
						    WLR_EDGE_LEFT |
						    WLR_EDGE_RIGHT);
		view->pending_dirty = false;
		struct wlr_box content = {
			.x = geo.x + border,
			.y = geo.y + border,
			.width = content_w,
			.height = content_h,
		};
		sweets_view_configure(view, content);
		sweets_layout_commit_geometry(
			view, geo.x, geo.y, content_w, content_h);
		return;
	}

	// Tiled edges make cell-based clients fill the configured slot
	uint32_t tiled =
		WLR_EDGE_TOP | WLR_EDGE_BOTTOM | WLR_EDGE_LEFT | WLR_EDGE_RIGHT;
	sweets_view_set_tiled(view, tiled);

	// Hand the target slot to the layout transaction; it freezes,
	// configures, and reveals every view together once the clients have
	// caught up
	sweets_txn_stage(view, geo.x, geo.y, content_w, content_h);
}

int sweets_layout_master_extent(const struct sweets_config *config,
	int usable_span, int tiled_count, double master_percent) {
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(config, (size_t)tiled_count);
	if (tiled_count <= 1) {
		return usable_span - 2 * gaps.outer;
	}
	return (int)((usable_span - 2 * gaps.outer - gaps.inner) *
		     master_percent / 100.0);
}

bool sweets_arrange_view_skips_tiling(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->minimized || view->floating ||
	       view->mode != SWEETS_VIEW_NORMAL ||
	       sweets_grab_view_moving(compositor, view);
}

bool sweets_layout_view_is_sole_tiled(struct sweets_view *view) {
	struct sweets_compositor *compositor = view->compositor;
	if (view->workspace == NULL ||
		sweets_arrange_view_skips_tiling(compositor, view)) {
		return false;
	}
	int tiled = 0;
	struct sweets_view *other;
	wl_list_for_each (other, &view->workspace->views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, other) &&
			++tiled > 1) {
			return false;
		}
	}
	return tiled == 1;
}

static bool special_box(struct sweets_output *output, struct sweets_view *view,
	struct wlr_box *out) {
	struct sweets_compositor *compositor = output->compositor;
	if (view->mode == SWEETS_VIEW_FULLSCREEN) {
		wlr_output_layout_get_box(
			compositor->output_layout, output->wlr_output, out);
		return true;
	}
	if (view->mode == SWEETS_VIEW_MAXIMIZED) {
		struct wlr_box area = output->usable_area;
		if (area.width <= 0 || area.height <= 0) {
			return false;
		}
		// Fill the usable area but keep the configured outer gap
		int gap = compositor->config->gap_outer;
		*out = (struct wlr_box){
			.x = area.x + gap,
			.y = area.y + gap,
			.width = area.width - 2 * gap,
			.height = area.height - 2 * gap,
		};
		return true;
	}
	return false;
}

sweets_layout_arrange_fn sweets_layout_get_arrange(
	enum sweets_layout_kind kind) {
	switch (kind) {
	case SWEETS_LAYOUT_MONOCLE:
		return sweets_layout_monocle_arrange;
	case SWEETS_LAYOUT_DWINDLE:
		return sweets_layout_dwindle_arrange;
	case SWEETS_LAYOUT_CENTERED_MASTER:
		return sweets_layout_centered_master_arrange;
	case SWEETS_LAYOUT_GRID:
		return sweets_layout_grid_arrange;
	case SWEETS_LAYOUT_COLUMNS:
		return sweets_layout_columns_arrange;
	case SWEETS_LAYOUT_DECK:
		return sweets_layout_deck_arrange;
	case SWEETS_LAYOUT_TILE:
		break;
	}
	return sweets_layout_tile_arrange;
}

static struct sweets_workspace *active_layout_target(
	struct sweets_compositor *compositor) {
	struct sweets_view *focused = sweets_view_focused(compositor);
	if (focused != NULL && sweets_special_workspace_contains(focused)) {
		return focused->workspace;
	}
	struct sweets_output *output = sweets_output_current(compositor);
	return output != NULL ? sweets_output_active_workspace(output) : NULL;
}

void sweets_layout_set_kind(
	struct sweets_compositor *compositor, enum sweets_layout_kind kind) {
	struct sweets_workspace *ws = active_layout_target(compositor);
	if (ws == NULL || ws->layout == kind) {
		return;
	}
	sweets_ws_slide_prepare_mutation(ws->output);
	enum sweets_layout_kind from = ws->layout;
	ws->layout = kind;
	sweets_layout_morph_prepare(ws, from, kind);
	sweets_layout_arrange(compositor);
	sweets_ipc_emit_layout(compositor, ws);
}

void sweets_layout_cycle_kind(struct sweets_compositor *compositor, int dir) {
	struct sweets_workspace *ws = active_layout_target(compositor);
	if (ws == NULL) {
		return;
	}
	const struct sweets_config *config = compositor->config;
	const enum sweets_layout_kind *list = config->layout_cycle;
	size_t len = config->layout_cycle_len;
	if (list == NULL || len == 0) {
		len = sweets_layout_kinds_all(&list);
	}
	sweets_layout_set_kind(compositor,
		sweets_layout_kind_cycle_in(list, len, ws->layout, dir));
}

void sweets_layout_set_master_position(struct sweets_compositor *compositor,
	enum sweets_master_position position) {
	struct sweets_workspace *ws = active_layout_target(compositor);
	if (ws == NULL || ws->master_position == position) {
		return;
	}
	sweets_ws_slide_prepare_mutation(ws->output);
	// Same anti-flash guarantee as a layout swap: the transaction holds the
	// old frame and occlusion skips mid-relayout views
	ws->master_position = position;
	sweets_layout_arrange(compositor);
	sweets_ipc_emit_layout(compositor, ws);
}

void sweets_layout_cycle_master_position(struct sweets_compositor *compositor) {
	struct sweets_workspace *ws = active_layout_target(compositor);
	if (ws == NULL) {
		return;
	}
	enum sweets_master_position next =
		ws->layout == SWEETS_LAYOUT_COLUMNS
			? sweets_master_position_toggle_axis(
				  ws->master_position)
			: sweets_master_position_next(ws->master_position);
	sweets_layout_set_master_position(compositor, next);
}

void sweets_layout_grid_balance(struct sweets_compositor *compositor) {
	struct sweets_workspace *ws = active_layout_target(compositor);
	if (ws == NULL || ws->layout != SWEETS_LAYOUT_GRID) {
		return;
	}
	sweets_ws_slide_prepare_mutation(ws->output);
	for (int r = 0; r < SWEETS_GRID_MAX_ROWS; r++) {
		sweets_workspace_set_grid_row_weight(ws, r, 1.0);
	}
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		view->grid_weight = 1.0;
	}
	sweets_layout_arrange(compositor);
}

// Fullscreen and maximized views bypass tiling and cover their box
static void arrange_special_views(struct sweets_compositor *compositor,
	struct sweets_output *output, struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		struct wlr_box box;
		if (!view->minimized && special_box(output, view, &box)) {
			sweets_arrange_apply_geometry(compositor, view, box);
		}
	}
}

void sweets_layout_arrange_workspace(struct sweets_compositor *compositor,
	struct sweets_output *output, struct sweets_workspace *workspace) {
	if (output == NULL || workspace == NULL) {
		return;
	}
	arrange_special_views(compositor, output, workspace);

	// Tile inside the area left by exclusive layer surfaces
	struct wlr_box area = output->usable_area;
	if (area.width > 0 && area.height > 0) {
		struct sweets_slot_list slots;
		sweets_slot_list_build(&slots, compositor, workspace);
		struct sweets_arrange_ctx ctx = {
			.compositor = compositor,
			.output = output,
			.workspace = workspace,
			.area = area,
			.slots = &slots,
		};
		sweets_layout_get_arrange(workspace->layout)(&ctx);
		sweets_slot_list_finish(&slots);
	}
	sweets_layout_morph_prepare_staged(workspace);

	sweets_layout_apply_occlusion(workspace);
	sweets_tabbar_update(workspace);
}

static void arrange_output(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	sweets_layout_arrange_workspace(compositor, output,
		&output->workspaces[output->active_workspace]);
}

void sweets_layout_arrange(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		arrange_output(compositor, output);
	}
	sweets_special_workspace_arrange(compositor);
	// Every staged slot from this relayout applies together
	sweets_txn_commit(compositor);
}
