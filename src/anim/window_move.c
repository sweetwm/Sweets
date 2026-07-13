#include "anim/window_move.h"

#include <math.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/bezier.h"
#include "anim/window_move_mask.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool should_move_anim(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->scene_tree == NULL || !view->scene_tree->node.enabled) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	if (!config->anim_enabled || !config->anim_window_move_enabled ||
		config->anim_window_move_ms <= 0) {
		return false;
	}
	return sweets_workspace_is_visible(view->workspace);
}

static int lerp_i(int a, int b, double t) {
	return (int)lround((double)a + ((double)b - (double)a) * t);
}

double sweets_anim_move_progress(struct sweets_view *view) {
	if (view == NULL || !view->move_anim_active) {
		return 1.0;
	}
	double duration = view->compositor->config->anim_window_move_ms;
	double t = duration > 0.0
			   ? sweets_timer_elapsed_ms(&view->move_anim_start) /
				     duration
			   : 1.0;
	if (t <= 0.0) {
		return 0.0;
	}
	if (t >= 1.0) {
		return 1.0;
	}
	return sweets_bezier_eval(
		&view->compositor->config->anim_window_move_curve, t);
}

struct wlr_box sweets_anim_move_visual_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	return (struct wlr_box){
		.x = view->move_cur_x,
		.y = view->move_cur_y,
		.width = view->move_cur_w + 2 * border,
		.height = view->move_cur_h + 2 * border,
	};
}

static void clip_live_surface(struct sweets_view *view, int w, int h) {
	if (view->surface_tree == NULL) {
		return;
	}
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x,
		.y = geo.y,
		.width = w,
		.height = h,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
}

// Move the frame and reveal natural-size content through a transient clip
static void apply_box(struct sweets_view *view, int x, int y, int w, int h) {
	if (w < 1) {
		w = 1;
	}
	if (h < 1) {
		h = 1;
	}
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	sweets_border_set_content(view, w, h);
	if (view->move_uses_saved_buffer) {
		sweets_view_clip_saved_buffer(view, w, h);
	} else {
		clip_live_surface(view, w, h);
	}
	view->move_cur_x = x;
	view->move_cur_y = y;
	view->move_cur_w = w;
	view->move_cur_h = h;
}

// Land the committed target: natural buffer, real slot clip, occlusion re-run
static void settle(struct sweets_view *view) {
	view->move_anim_active = false;
	view->move_anim_target_occluded = false;
	wlr_scene_node_set_position(
		&view->scene_tree->node, view->move_to_x, view->move_to_y);
	sweets_border_set_content(view, view->move_to_w, view->move_to_h);
	if (view->move_uses_saved_buffer) {
		sweets_view_remove_saved_buffer(view);
	}
	view->move_uses_saved_buffer = false;
	clip_live_surface(view, view->move_to_w, view->move_to_h);

	sweets_layout_apply_occlusion(view->workspace);
	sweets_close_snapshots_maybe_finish(view->compositor, view->workspace);
	sweets_trace_reveal("move settle");
}

void sweets_anim_move_begin(
	struct sweets_view *view, int fx, int fy, int fw, int fh) {
	if (!should_move_anim(view)) {
		sweets_anim_move_forget(view);
		return;
	}

	int tx = view->scene_tree->node.x;
	int ty = view->scene_tree->node.y;
	int tw = view->tile_w;
	int th = view->tile_h;

	// An interrupted animation continues from its current visual box
	if (view->move_anim_active) {
		fx = view->move_cur_x;
		fy = view->move_cur_y;
		fw = view->move_cur_w;
		fh = view->move_cur_h;
	}
	if (fx == tx && fy == ty && fw == tw && fh == th) {
		if (view->move_anim_active) {
			settle(view);
		} else {
			view->move_anim_target_occluded = false;
		}
		return;
	}

	bool size_changed = fw != tw || fh != th;
	bool shrink = fw >= tw && fh >= th;
	bool grow = fw <= tw && fh <= th;
	view->move_uses_saved_buffer =
		size_changed && (shrink || view->move_anim_target_occluded) &&
		sweets_view_has_saved_buffer(view);
	if (!view->move_uses_saved_buffer) {
		sweets_view_remove_saved_buffer(view);
	}
	if (size_changed && !shrink && !grow &&
		!view->move_anim_target_occluded) {
		// Mixed-axis resize has no single natural buffer that covers
		// every intermediate box; snap size but preserve the positional
		// glide
		fw = tw;
		fh = th;
	}

	view->move_from_x = fx;
	view->move_from_y = fy;
	view->move_from_w = fw;
	view->move_from_h = fh;
	view->move_to_x = tx;
	view->move_to_y = ty;
	view->move_to_w = tw;
	view->move_to_h = th;
	view->move_anim_active = true;
	sweets_timer_start(&view->move_anim_start);
	apply_box(view, fx, fy, fw, fh);
	if (view->workspace->output != NULL) {
		wlr_output_schedule_frame(view->workspace->output->wlr_output);
	}
	sweets_trace_reveal("move begin %dx%d@%d,%d -> %dx%d@%d,%d", fw, fh, fx,
		fy, tw, th, tx, ty);
}

bool sweets_anim_move_tick(struct sweets_output *output) {
	const struct sweets_config *config = output->compositor->config;
	struct sweets_workspace *workspace =
		sweets_output_active_workspace(output);
	if (workspace == NULL) {
		return false;
	}
	double duration = config->anim_window_move_ms;
	bool any = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->move_anim_active) {
			continue;
		}
		double elapsed =
			sweets_timer_elapsed_ms(&view->move_anim_start);
		if ((duration <= 0.0 || elapsed >= duration) &&
			!view->move_anim_target_occluded) {
			settle(view);
			continue;
		}
		if (view->move_anim_target_occluded) {
			apply_box(view, view->move_from_x, view->move_from_y,
				view->move_from_w, view->move_from_h);
		} else {
			double e = sweets_anim_move_progress(view);
			apply_box(view,
				lerp_i(view->move_from_x, view->move_to_x, e),
				lerp_i(view->move_from_y, view->move_to_y, e),
				lerp_i(view->move_from_w, view->move_to_w, e),
				lerp_i(view->move_from_h, view->move_to_h, e));
		}
		any = true;
	}
	bool visible_active = false;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->move_anim_active &&
			!view->move_anim_target_occluded) {
			visible_active = true;
		}
		if (view->move_anim_target_occluded) {
			sweets_anim_move_apply_target_mask(view);
		}
	}
	if (!visible_active) {
		struct sweets_view *tmp;
		wl_list_for_each_safe (view, tmp, &workspace->views, link) {
			if (view->move_anim_active &&
				view->move_anim_target_occluded &&
				(duration <= 0.0 ||
					sweets_timer_elapsed_ms(
						&view->move_anim_start) >=
						duration)) {
				settle(view);
			}
		}
	}
	return any;
}

void sweets_anim_move_reapply(struct sweets_view *view) {
	if (view == NULL || !view->move_anim_active) {
		return;
	}
	apply_box(view, view->move_cur_x, view->move_cur_y, view->move_cur_w,
		view->move_cur_h);
	sweets_anim_move_apply_target_mask(view);
}

void sweets_anim_move_finish_workspace(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->move_anim_active) {
			settle(view);
		}
	}
}

void sweets_anim_move_forget(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	view->move_anim_target_occluded = false;
	if (!view->move_anim_active) {
		return;
	}
	view->move_anim_active = false;
	view->move_uses_saved_buffer = false;
	clip_live_surface(view, view->tile_w, view->tile_h);
}
