#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/edges.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "input/grab.h"
#include "input/input.h"
#include "layout/gaps.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/resize_transaction.h"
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

static void apply_geometry(struct sweets_compositor *compositor,
	struct sweets_view *view, struct wlr_box geo, bool defer_visible) {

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

	if (view->type == SWEETS_VIEW_XWAYLAND &&
		compositor->seat->grab.mode == SWEETS_GRAB_RESIZE &&
		!view->floating && view->mode == SWEETS_VIEW_NORMAL &&
		view->workspace == compositor->resize_workspace) {
		sweets_view_set_tiled(view, WLR_EDGE_TOP | WLR_EDGE_BOTTOM |
						    WLR_EDGE_LEFT |
						    WLR_EDGE_RIGHT);
		view->staged_dirty = false;
		sweets_resize_transaction_stage(
			view, geo.x, geo.y, content_w, content_h);
		return;
	}

	if (view->type == SWEETS_VIEW_XWAYLAND) {
		sweets_view_set_tiled(view, WLR_EDGE_TOP | WLR_EDGE_BOTTOM |
						    WLR_EDGE_LEFT |
						    WLR_EDGE_RIGHT);
		view->staged_dirty = false;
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

	// Tiled edges make cell-based clients fill the configured slot
	uint32_t tiled =
		WLR_EDGE_TOP | WLR_EDGE_BOTTOM | WLR_EDGE_LEFT | WLR_EDGE_RIGHT;
	sweets_view_set_tiled(view, tiled);
	view->staged_dirty = false;

	if (compositor->seat->grab.mode == SWEETS_GRAB_RESIZE &&
		!view->floating && view->mode == SWEETS_VIEW_NORMAL) {
		sweets_resize_transaction_stage(
			view, geo.x, geo.y, content_w, content_h);
		return;
	}

	if (content_w == view->tile_w && content_h == view->tile_h) {
		// Reposition immediately when no new client buffer is needed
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

	struct wlr_box content = {
		.x = geo.x + border,
		.y = geo.y + border,
		.width = content_w,
		.height = content_h,
	};
	uint32_t serial = sweets_view_configure(view, content);
	sweets_trace_reveal("view=%p configure serial=%u pos=%d,%d size=%dx%d "
			    "old=%dx%d revealed=%d",
		(void *)view, serial, geo.x, geo.y, content_w, content_h,
		view->tile_w, view->tile_h, view->revealed);

	// Discrete relayouts wait for the configured client size
	view->pending_x = geo.x;
	view->pending_y = geo.y;
	view->pending_w = content_w;
	view->pending_h = content_h;
	view->pending_dirty = true;
	sweets_trace_reveal("view=%p pending-slot pos=%d,%d size=%dx%d",
		(void *)view, geo.x, geo.y, content_w, content_h);
}

int sweets_layout_master_width(const struct sweets_config *config,
	int usable_width, int tiled_count, double master_percent) {
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(config, (size_t)tiled_count);
	if (tiled_count <= 1) {
		return usable_width - 2 * gaps.outer;
	}
	return (int)((usable_width - 2 * gaps.outer - gaps.inner) *
		     master_percent / 100.0);
}

static bool view_move_dragged(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	struct sweets_seat *seat = compositor->seat;
	return seat != NULL && seat->grab.mode == SWEETS_GRAB_MOVE &&
	       seat->grab.view == view;
}

static bool view_skips_tiling(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->minimized || view->floating ||
	       view->mode != SWEETS_VIEW_NORMAL ||
	       view_move_dragged(compositor, view);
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

// A view is "settled big" once its cover-sized buffer has actually landed
static bool cover_settled(struct sweets_view *view) {
	return view->revealed && !view->pending_dirty;
}

// A transparent maximized/fullscreen window composites over whatever it covers,
// doubling the alpha and darkening the scene. Hide the covered windows so only
// the wallpaper shows through. The hide/show stays in step with the cover's
// real geometry: a window growing into cover hides siblings only once its big
// buffer lands, and one shrinking out of cover keeps them hidden until it has
// shrunk back. Otherwise the transparent window briefly overlaps still-visible
// siblings and flashes dark. Visible workspaces only
void sweets_layout_apply_occlusion(struct sweets_workspace *workspace) {
	if (!sweets_workspace_is_visible(workspace)) {
		return;
	}
	struct sweets_view *view;
	// A window that finished shrinking back is no longer a cover
	wl_list_for_each (view, &workspace->views, link) {
		if (view->vacating_cover && view->mode == SWEETS_VIEW_NORMAL &&
			!view->pending_dirty) {
			view->vacating_cover = false;
		}
	}

	struct sweets_view *fullscreen = NULL;
	struct sweets_view *other = NULL; // settled maximized or still vacating
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized) {
			continue;
		}
		if (view->mode == SWEETS_VIEW_FULLSCREEN &&
			cover_settled(view)) {
			fullscreen = view;
		} else if ((view->mode == SWEETS_VIEW_MAXIMIZED &&
				   cover_settled(view)) ||
			   view->vacating_cover) {
			other = view;
		}
	}
	struct sweets_view *cover = fullscreen != NULL ? fullscreen : other;

	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->close_requested ||
			!view->revealed) {
			continue;
		}
		// Fullscreen covers every sibling; a maximized window covers
		// the tiled views but not the floating ones stacked above it
		bool occluded = cover != NULL && view != cover &&
				(fullscreen != NULL || !view->floating);
		wlr_scene_node_set_enabled(&view->scene_tree->node, !occluded);
	}
}

static void arrange_tiled(struct sweets_compositor *compositor,
	struct sweets_output *output, struct sweets_workspace *workspace,
	bool commit_resize) {
	struct wl_list *views = &workspace->views;

	// Fullscreen and maximized views bypass tiling and cover their box
	struct sweets_view *view;
	wl_list_for_each (view, views, link) {
		struct wlr_box box;
		if (!view->minimized && special_box(output, view, &box)) {
			apply_geometry(compositor, view, box, false);
		}
	}

	// Tile inside the area left by exclusive layer surfaces
	struct wlr_box area = output->usable_area;
	if (area.width <= 0 || area.height <= 0) {
		return;
	}

	int count = 0;
	double stack_weight = 0.0;
	wl_list_for_each (view, views, link) {
		if (view_skips_tiling(compositor, view)) {
			continue;
		}
		if (count > 0) {
			stack_weight += view->stack_weight;
		}
		count++;
	}
	if (count == 0) {
		return;
	}

	int stack_count = count - 1;
	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);
	int master_w = sweets_layout_master_width(compositor->config,
		area.width, count, sweets_workspace_master_percent(workspace));
	int stack_w = area.width - 2 * gaps.outer - gaps.inner - master_w;
	int stack_h =
		area.height - 2 * gaps.outer - gaps.inner * (stack_count - 1);

	int index = 0;
	int stack_y = area.y + gaps.outer;
	bool defer_visible = false;
	wl_list_for_each (view, views, link) {
		if (view->type == SWEETS_VIEW_XWAYLAND) {
			continue;
		}
		if (!view_skips_tiling(compositor, view) && !view->revealed) {
			defer_visible = true;
			break;
		}
	}

	wl_list_for_each (view, views, link) {
		if (view_skips_tiling(compositor, view)) {
			continue;
		}
		struct wlr_box geo;
		if (index == 0) {
			geo.x = area.x + gaps.outer;
			geo.y = area.y + gaps.outer;
			geo.width = master_w;
			geo.height = area.height - 2 * gaps.outer;
		} else {
			int si = index - 1;
			geo.x = area.x + gaps.outer + master_w + gaps.inner;
			geo.y = stack_y;
			geo.width = stack_w;

			if (si == stack_count - 1) {
				geo.height =
					(area.y + area.height - gaps.outer) -
					stack_y;
			} else {
				geo.height = (int)((double)stack_h *
						   view->stack_weight /
						   stack_weight);
			}
			stack_y += geo.height + gaps.inner;
		}
		apply_geometry(compositor, view, geo, defer_visible);
		index++;
	}
	if (compositor->seat->grab.mode == SWEETS_GRAB_RESIZE) {
		sweets_resize_transaction_commit(compositor, workspace);
	}
}

void sweets_layout_arrange_workspace(struct sweets_compositor *compositor,
	struct sweets_output *output, struct sweets_workspace *workspace,
	bool commit_resize) {
	if (output == NULL || workspace == NULL) {
		return;
	}
	arrange_tiled(compositor, output, workspace, commit_resize);
	// Resize transaction owns node visibility while active; skip occlusion
	// to avoid re-enabling live views that capture_workspace just hid
	if (compositor->resize_workspace != workspace ||
		!compositor->resize_transaction_active) {
		sweets_layout_apply_occlusion(workspace);
	}
}

static void arrange_output(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	sweets_layout_arrange_workspace(compositor, output,
		&output->workspaces[output->active_workspace], true);
}

void sweets_layout_arrange(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		arrange_output(compositor, output);
	}
	sweets_special_workspace_arrange(compositor);
}
