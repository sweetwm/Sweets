#include "anim/workspace_slide.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/easing.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/tabbar.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static int imax(int a, int b) {
	return a > b ? a : b;
}

static bool region_clear(struct sweets_compositor *compositor,
	struct sweets_output *self, struct wlr_box region) {
	struct sweets_output *o;
	wl_list_for_each (o, &compositor->outputs, link) {
		if (o == self) {
			continue;
		}
		struct wlr_box ob;
		wlr_output_layout_get_box(
			compositor->output_layout, o->wlr_output, &ob);
		struct wlr_box tmp;
		if (wlr_box_intersection(&tmp, &region, &ob)) {
			return false;
		}
	}
	return true;
}

static bool axis_clear(struct sweets_compositor *compositor,
	struct sweets_output *self, struct wlr_box box, bool vertical) {
	struct wlr_box lo = box, hi = box;
	if (vertical) {
		lo.y -= box.height;
		hi.y += box.height;
	} else {
		lo.x -= box.width;
		hi.x += box.width;
	}
	return region_clear(compositor, self, lo) &&
	       region_clear(compositor, self, hi);
}

static bool pick_axis(struct sweets_compositor *compositor,
	struct sweets_output *output, struct wlr_box box, bool *vertical) {
	switch (compositor->config->anim_workspace_direction) {
	case SWEETS_ANIM_DIR_HORIZONTAL:
		*vertical = false;
		return true;
	case SWEETS_ANIM_DIR_VERTICAL:
		*vertical = true;
		return true;
	default: // AUTO: prefer horizontal, fall back to a neighbor-free axis
		if (axis_clear(compositor, output, box, false)) {
			*vertical = false;
			return true;
		}
		if (axis_clear(compositor, output, box, true)) {
			*vertical = true;
			return true;
		}
		return false;
	}
}

static void refresh_content_size(struct sweets_view *view) {
	if (!view->floating && view->tile_w > 0) {
		view->slide_content_w = view->tile_w;
		view->slide_content_h = view->tile_h;
	} else {
		sweets_border_content_size(
			view, &view->slide_content_w, &view->slide_content_h);
	}
}

static void capture_view_base(struct sweets_view *view) {
	if (!view->floating && view->txn_member) {
		view->slide_base_x = view->pending_x;
		view->slide_base_y = view->pending_y;
	} else {
		view->slide_base_x = view->scene_tree->node.x;
		view->slide_base_y = view->scene_tree->node.y;
	}
	view->slide_off = false;
	view->slide_animating = true;
	refresh_content_size(view);
}

static void capture_base(struct sweets_output *output, int index) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		if (view->minimized) {
			continue;
		}
		capture_view_base(view);
	}
}

// Clear the animating flag once a workspace's views have settled to base
static void clear_animating(struct sweets_output *output, int index) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		view->slide_animating = false;
	}
}

static void clip_view(struct sweets_view *view, struct wlr_box ob) {
	if (view->surface_tree == NULL) {
		return;
	}
	int b = sweets_border_width(view);
	int nx = view->scene_tree->node.x;
	int ny = view->scene_tree->node.y;
	int cw = view->slide_content_w;
	int ch = view->slide_content_h;
	int outer_w = cw + 2 * b;
	int outer_h = ch + 2 * b;

	int over_l = imax(0, ob.x - nx);
	int over_t = imax(0, ob.y - ny);
	int over_r = imax(0, (nx + outer_w) - (ob.x + ob.width));
	int over_b = imax(0, (ny + outer_h) - (ob.y + ob.height));

	// content cut past the border on each edge, and what remains visible
	int cut_l = imax(0, over_l - b);
	int cut_r = imax(0, over_r - b);
	int cut_t = imax(0, over_t - b);
	int cut_b = imax(0, over_b - b);
	int vis_w = cw - cut_l - cut_r;
	int vis_h = ch - cut_t - cut_b;

	if (vis_w <= 0 || vis_h <= 0) {
		if (view->scene_tree->node.enabled) {
			view->slide_off = true;
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, false);
		}
		return;
	}
	if (view->slide_off) {
		view->slide_off = false;
		wlr_scene_node_set_enabled(&view->scene_tree->node, true);
	}
	if (!view->scene_tree->node.enabled) {
		return;
	}

	bool tiled = !view->floating && view->tile_w > 0 && view->tile_h > 0;
	if ((over_l | over_t | over_r | over_b) == 0 && !tiled) {
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, NULL);
	} else {
		struct wlr_box geo = sweets_view_geometry(view);
		struct wlr_box clip = {
			.x = geo.x + cut_l,
			.y = geo.y + cut_t,
			.width = vis_w,
			.height = vis_h,
		};
		wlr_scene_subsurface_tree_set_clip(
			&view->surface_tree->node, &clip);
	}

	struct wlr_box vis = {
		.x = over_l,
		.y = over_t,
		.width = outer_w - over_l - over_r,
		.height = outer_h - over_t - over_b,
	};
	sweets_border_clip(view, cw, ch, vis);
}

static void offset_workspace(
	struct sweets_output *output, int index, double offset) {
	struct wlr_box ob;
	wlr_output_layout_get_box(
		output->compositor->output_layout, output->wlr_output, &ob);
	bool vertical = output->ws_slide.vertical;
	int dx = vertical ? 0 : (int)offset;
	int dy = vertical ? (int)offset : 0;
	struct sweets_workspace *workspace = &output->workspaces[index];
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized) {
			continue;
		}
		if (!view->slide_animating) {
			capture_view_base(view);
		}
		wlr_scene_node_set_position(&view->scene_tree->node,
			view->slide_base_x + dx, view->slide_base_y + dy);
		clip_view(view, ob);
	}
	if (workspace->group_bars_tree != NULL &&
		workspace->group_bars_tree->node.enabled) {
		wlr_scene_node_set_position(
			&workspace->group_bars_tree->node, dx, dy);
		sweets_tabbar_slide_clip(workspace, ob);
	}
}

static void set_workspace_enabled(
	struct sweets_output *output, int index, bool enabled) {
	struct sweets_workspace *workspace = &output->workspaces[index];
	if (enabled) {
		struct sweets_view *view;
		wl_list_for_each (view, &workspace->views, link) {
			if (view->minimized) {
				continue;
			}
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, true);
		}
		sweets_layout_apply_occlusion_forced(workspace);
		sweets_tabbar_show(workspace);
		return;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		wlr_scene_node_set_enabled(&view->scene_tree->node, false);
	}
	sweets_tabbar_hide(workspace);
}

static double slide_lerp(double from, double to, double eased) {
	return from + (to - from) * eased;
}

static double slide_progress(const struct sweets_ws_slide *slide) {
	double t = sweets_timer_elapsed_ms(&slide->start) / slide->duration_ms;
	if (t < 0.0) {
		t = 0.0;
	}
	if (t > 1.0) {
		t = 1.0;
	}
	return sweets_ease_out_cubic(t);
}

static void settle(struct sweets_output *output) {
	struct sweets_ws_slide *slide = &output->ws_slide;
	offset_workspace(output, slide->in_index, 0.0);
	offset_workspace(output, slide->out_index, 0.0);
	clear_animating(output, slide->in_index);
	clear_animating(output, slide->out_index);
	set_workspace_enabled(output, slide->out_index, false);
	slide->active = false;
	sweets_trace_reveal("ws-slide settle output=%s ws=%d",
		output->wlr_output->name, slide->in_index);
}

static void slide_start_fresh(struct sweets_output *output, int old_index,
	int new_index, int duration) {
	struct sweets_compositor *compositor = output->compositor;
	struct wlr_box box;
	wlr_output_layout_get_box(
		compositor->output_layout, output->wlr_output, &box);
	if (box.width <= 0 || box.height <= 0) {
		return;
	}

	// slide axis: AUTO avoids neighbor outputs, else honor the config
	bool vertical;
	if (!pick_axis(compositor, output, box, &vertical)) {
		return; // boxed in on both axes: switch instantly, no slide
	}

	set_workspace_enabled(output, old_index, true);

	capture_base(output, old_index);
	capture_base(output, new_index);

	int dir = new_index > old_index ? 1 : -1;
	double distance = vertical ? box.height : box.width;
	output->ws_slide = (struct sweets_ws_slide){
		.active = true,
		.vertical = vertical,
		.out_index = old_index,
		.in_index = new_index,
		.out_from = 0.0,
		.out_to = -(double)dir * distance,
		.in_from = (double)dir * distance,
		.in_to = 0.0,
		.distance = distance,
		.duration_ms = duration,
	};
	sweets_timer_start(&output->ws_slide.start);

	offset_workspace(output, new_index, output->ws_slide.in_from);
	wlr_output_schedule_frame(output->wlr_output);
	sweets_trace_reveal(
		"ws-slide begin output=%s %d->%d %s dist=%d dur=%dms",
		output->wlr_output->name, old_index, new_index,
		vertical ? "vert" : "horiz", (int)distance, duration);
}

static void slide_retarget(struct sweets_output *output, int new_index) {
	struct sweets_ws_slide old = output->ws_slide;
	double eased = slide_progress(&old);
	double cur_out = slide_lerp(old.out_from, old.out_to, eased);
	double cur_in = slide_lerp(old.in_from, old.in_to, eased);

	int leaving = old.in_index;
	int arriving = new_index;
	double distance = old.distance;
	int dir = arriving > leaving ? 1 : -1;

	double arriving_from;
	if (arriving == old.out_index) {
		arriving_from = cur_out;
	} else {
		offset_workspace(output, old.out_index, 0.0);
		set_workspace_enabled(output, old.out_index, false);
		clear_animating(output, old.out_index);
		capture_base(output, arriving);
		arriving_from = (double)dir * distance;
	}

	set_workspace_enabled(output, leaving, true);
	set_workspace_enabled(output, arriving, true);

	output->ws_slide = (struct sweets_ws_slide){
		.active = true,
		.vertical = old.vertical,
		.out_index = leaving,
		.in_index = arriving,
		.out_from = cur_in,
		.out_to = -(double)dir * distance,
		.in_from = arriving_from,
		.in_to = 0.0,
		.distance = distance,
		.duration_ms = old.duration_ms,
	};
	sweets_timer_start(&output->ws_slide.start);

	offset_workspace(output, leaving, cur_in);
	offset_workspace(output, arriving, arriving_from);
	wlr_output_schedule_frame(output->wlr_output);
	sweets_trace_reveal("ws-slide retarget output=%s %d->%d",
		output->wlr_output->name, leaving, arriving);
}

void sweets_ws_slide_begin(
	struct sweets_output *output, int old_index, int new_index) {
	if (output == NULL || old_index == new_index) {
		return;
	}
	struct sweets_compositor *compositor = output->compositor;

	int duration = compositor->config->anim_enabled
			       ? compositor->config->anim_workspace_ms
			       : 0;
	if (duration <= 0) {
		if (output->ws_slide.active) {
			settle(output);
		}
		return; // animations disabled
	}

	if (output->ws_slide.active) {
		slide_retarget(output, new_index);
		return;
	}
	slide_start_fresh(output, old_index, new_index, duration);
}

bool sweets_ws_slide_tick(struct sweets_output *output) {
	struct sweets_ws_slide *slide = &output->ws_slide;
	if (!slide->active) {
		return false;
	}
	double t = sweets_timer_elapsed_ms(&slide->start) / slide->duration_ms;
	if (t >= 1.0) {
		settle(output);
		return false;
	}
	double eased = sweets_ease_out_cubic(t);
	offset_workspace(output, slide->out_index,
		slide_lerp(slide->out_from, slide->out_to, eased));
	offset_workspace(output, slide->in_index,
		slide_lerp(slide->in_from, slide->in_to, eased));
	return true;
}

void sweets_ws_slide_abort(struct sweets_output *output) {
	if (output == NULL || !output->ws_slide.active) {
		return;
	}
	settle(output);
}

void sweets_ws_slide_reclip(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	struct sweets_output *output = view->workspace->output;
	if (output == NULL || !output->ws_slide.active) {
		return;
	}
	struct wlr_box ob;
	wlr_output_layout_get_box(
		output->compositor->output_layout, output->wlr_output, &ob);
	refresh_content_size(view);
	clip_view(view, ob);
}
