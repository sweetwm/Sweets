#include "anim/window_open.h"

#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>

#include "anim/bezier.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static double clamp01(double v) {
	if (v < 0.0) {
		return 0.0;
	}
	if (v > 1.0) {
		return 1.0;
	}
	return v;
}

static void set_buffer_opacity(
	struct wlr_scene_buffer *buffer, int sx, int sy, void *data) {
	wlr_scene_buffer_set_opacity(buffer, *(float *)data);
}

// Fade the whole window as a unit: content buffers and the border rects
static void set_window_opacity(struct sweets_view *view, float opacity) {
	wlr_scene_node_for_each_buffer(
		&view->surface_tree->node, set_buffer_opacity, &opacity);
	sweets_border_set_opacity(view, opacity);
}

bool sweets_anim_open_should_fade(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	if (!config->anim_enabled || !config->anim_window_open_enabled ||
		config->anim_window_open_ms <= 0) {
		return false;
	}
	// nothing to watch fade in on a workspace the user is not viewing
	return sweets_workspace_is_visible(view->workspace);
}

void sweets_anim_open_begin(struct sweets_view *view) {
	if (!sweets_anim_open_should_fade(view)) {
		return;
	}
	const struct sweets_config *config = view->compositor->config;

	set_window_opacity(view, 0.0f);
	view->open_anim_active = true;
	sweets_timer_start(&view->open_anim_start);
	if (view->workspace->output != NULL) {
		wlr_output_schedule_frame(view->workspace->output->wlr_output);
	}
	sweets_trace_reveal(
		"open-fade begin dur=%dms", config->anim_window_open_ms);
}

bool sweets_anim_open_tick(struct sweets_output *output) {
	const struct sweets_config *config = output->compositor->config;
	struct sweets_workspace *workspace =
		sweets_output_active_workspace(output);
	if (workspace == NULL) {
		return false;
	}
	double duration = config->anim_window_open_ms;
	bool any = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!view->open_anim_active) {
			continue;
		}
		double t = duration > 0.0 ? sweets_timer_elapsed_ms(
						    &view->open_anim_start) /
						    duration
					  : 1.0;
		if (t >= 1.0) {
			set_window_opacity(view, 1.0f);
			view->open_anim_active = false;
			sweets_trace_reveal("open-fade settle");
			continue;
		}
		double eased =
			sweets_bezier_eval(&config->anim_window_open_curve, t);
		set_window_opacity(view, (float)clamp01(eased));
		any = true;
	}
	return any;
}

void sweets_anim_open_forget(struct sweets_view *view) {
	if (view == NULL || !view->open_anim_active) {
		return;
	}
	view->open_anim_active = false;
	// restore full opacity so a later remap never inherits a mid-fade value
	set_window_opacity(view, 1.0f);
}
