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

static void offset_workspace(
	struct sweets_output *output, int index, double offset) {
	bool vertical = output->ws_slide.vertical;
	int dx = vertical ? 0 : (int)offset;
	int dy = vertical ? (int)offset : 0;
	struct sweets_view *view;
	wl_list_for_each (view, &output->workspaces[index].views, link) {
		if (view->minimized) {
			continue;
		}
		wlr_scene_node_set_position(&view->scene_tree->node,
			view->slide_base_x + dx, view->slide_base_y + dy);
	}
}

static bool boxes_intersect(struct wlr_box a, struct wlr_box b) {
	return a.x < b.x + b.width && b.x < a.x + a.width &&
	       a.y < b.y + b.height && b.y < a.y + a.height;
}

static bool region_clear(struct sweets_output *output, struct wlr_box region) {
	struct sweets_output *other;
	wl_list_for_each (other, &output->compositor->outputs, link) {
		if (other == output) {
			continue;
		}
		struct wlr_box ob;
		wlr_output_layout_get_box(output->compositor->output_layout,
			other->wlr_output, &ob);
		if (ob.width > 0 && boxes_intersect(region, ob)) {
			return false;
		}
	}
	return true;
}

static bool pick_axis(
	struct sweets_output *output, struct wlr_box box, bool *vertical) {
	struct wlr_box left = box, right = box;
	left.x -= box.width;
	right.x += box.width;
	if (region_clear(output, left) && region_clear(output, right)) {
		*vertical = false;
		return true;
	}
	struct wlr_box up = box, down = box;
	up.y -= box.height;
	down.y += box.height;
	if (region_clear(output, up) && region_clear(output, down)) {
		*vertical = true;
		return true;
	}
	return false;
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
	if (box.width <= 0 || box.height <= 0) {
		return;
	}

	// axis: forced by config, else auto-pick one clear of neighbor monitors
	bool vertical = false;
	switch (compositor->config->anim_workspace_direction) {
	case SWEETS_ANIM_DIR_HORIZONTAL:
		vertical = false;
		break;
	case SWEETS_ANIM_DIR_VERTICAL:
		vertical = true;
		break;
	case SWEETS_ANIM_DIR_AUTO:
		if (!pick_axis(output, box, &vertical)) {
			return; // boxed in on both axes: switch instantly
		}
		break;
	}

	// settle any in-flight slide before starting a fresh one
	if (output->ws_slide.active) {
		settle(output);
	}

	set_workspace_enabled(output, old_index, true);

	capture_base(output, old_index);
	capture_base(output, new_index);

	int dir = new_index > old_index ? 1 : -1;
	double distance = vertical ? box.height : box.width;
	output->ws_slide = (struct sweets_ws_slide){
		.active = true,
		.vertical = vertical,
		.old_index = old_index,
		.new_index = new_index,
		.dir = dir,
		.distance = distance,
		.duration_ms = duration,
	};
	sweets_timer_start(&output->ws_slide.start);

	offset_workspace(output, new_index, (double)dir * distance);
	wlr_output_schedule_frame(output->wlr_output);
	sweets_trace_reveal(
		"ws-slide begin output=%s %d->%d %s dist=%d dur=%dms",
		output->wlr_output->name, old_index, new_index,
		vertical ? "vert" : "horiz", (int)distance, duration);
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
