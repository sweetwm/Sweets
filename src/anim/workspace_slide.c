#include "anim/workspace_slide.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/easing.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void capture_base(struct sweets_output *output, int index) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		if (view->minimized) {
			continue;
		}
		view->slide_base_x = view->scene_tree->node.x;
		view->slide_base_y = view->scene_tree->node.y;
	}
}

// Position a workspace's views at base + horizontal offset
static void offset_workspace(
	struct sweets_output *output, int index, double offset) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		if (view->minimized) {
			continue;
		}
		wlr_scene_node_set_position(&view->scene_tree->node,
			view->slide_base_x + (int)offset, view->slide_base_y);
	}
}

static void set_workspace_enabled(
	struct sweets_output *output, int index, bool enabled) {
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		wlr_scene_node_set_enabled(
			&view->scene_tree->node, enabled && !view->minimized);
	}
}

static void settle(struct sweets_output *output) {
	struct sweets_ws_slide *slide = &output->ws_slide;
	offset_workspace(output, slide->old_index, 0.0);
	offset_workspace(output, slide->new_index, 0.0);
	set_workspace_enabled(output, slide->old_index, false);
	slide->active = false;
	sweets_trace_reveal("ws-slide settle output=%s ws=%d",
		output->wlr_output->name, slide->new_index);
}

void sweets_ws_slide_begin(
	struct sweets_output *output, int old_index, int new_index) {
	if (output == NULL || old_index == new_index) {
		return;
	}
	struct sweets_compositor *compositor = output->compositor;
	int duration = compositor->config->anim_workspace_ms;
	if (duration <= 0) {
		return; // animations disabled
	}

	struct wlr_box box;
	wlr_output_layout_get_box(
		compositor->output_layout, output->wlr_output, &box);
	if (box.width <= 0) {
		return;
	}

	// settle any in-flight slide before starting a fresh one
	if (output->ws_slide.active) {
		settle(output);
	}

	set_workspace_enabled(output, old_index, true);

	capture_base(output, old_index);
	capture_base(output, new_index);

	int dir = new_index > old_index ? 1 : -1;
	output->ws_slide = (struct sweets_ws_slide){
		.active = true,
		.old_index = old_index,
		.new_index = new_index,
		.dir = dir,
		.distance = box.width,
		.duration_ms = duration,
	};
	sweets_timer_start(&output->ws_slide.start);

	offset_workspace(output, new_index, (double)dir * box.width);
	wlr_output_schedule_frame(output->wlr_output);
	sweets_trace_reveal("ws-slide begin output=%s %d->%d dist=%d dur=%dms",
		output->wlr_output->name, old_index, new_index, box.width,
		duration);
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
	offset_workspace(output, slide->old_index,
		-slide->distance * eased * slide->dir);
	offset_workspace(output, slide->new_index,
		slide->distance * (1.0 - eased) * slide->dir);
	return true;
}

void sweets_ws_slide_abort(struct sweets_output *output) {
	if (output == NULL || !output->ws_slide.active) {
		return;
	}
	settle(output);
}
