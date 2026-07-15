#include "anim/workspace/slide.h"
#include "anim/workspace/slide_clip.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/bezier.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/tabbar.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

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
	sweets_ws_slide_clip_capture(view);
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
		sweets_ws_slide_clip_view(view, ob);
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
	return sweets_bezier_eval(&slide->curve, t);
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
		.curve = compositor->config->anim_workspace_curve,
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
		.curve = old.curve,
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

	bool on = compositor->config->anim_enabled &&
		  compositor->config->anim_workspace_enabled;
	int duration = on ? compositor->config->anim_workspace_ms : 0;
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
	double eased = sweets_bezier_eval(&slide->curve, t);
	offset_workspace(output, slide->out_index,
		slide_lerp(slide->out_from, slide->out_to, eased));
	offset_workspace(output, slide->in_index,
		slide_lerp(slide->in_from, slide->in_to, eased));
	return true;
}

static void refresh_workspace_content(struct sweets_output *output, int index) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		if (!view->minimized) {
			sweets_ws_slide_clip_capture(view);
		}
	}
}

void sweets_ws_slide_reapply(struct sweets_output *output) {
	struct sweets_ws_slide *slide = &output->ws_slide;
	if (!slide->active) {
		return;
	}

	refresh_workspace_content(output, slide->out_index);
	refresh_workspace_content(output, slide->in_index);
	double eased = slide_progress(slide);
	offset_workspace(output, slide->out_index,
		slide_lerp(slide->out_from, slide->out_to, eased));
	offset_workspace(output, slide->in_index,
		slide_lerp(slide->in_from, slide->in_to, eased));
}

void sweets_ws_slide_abort(struct sweets_output *output) {
	if (output == NULL || !output->ws_slide.active) {
		return;
	}
	settle(output);
}

void sweets_ws_slide_prepare_mutation(struct sweets_output *output) {
	sweets_ws_slide_abort(output);
}

void sweets_ws_slide_prepare_view_mutation(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return;
	}
	sweets_ws_slide_prepare_mutation(view->workspace->output);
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
	sweets_ws_slide_clip_capture(view);
	sweets_ws_slide_clip_view(view, ob);
}
