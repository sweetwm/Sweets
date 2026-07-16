#include "anim/view/open.h"

#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>

#include "anim/bezier.h"
#include "anim/view/open_geometry.h"
#include "anim/view/open_timing.h"
#include "anim/view/open_zoom.h"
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
	if (view->surface_tree != NULL) {
		wlr_scene_node_for_each_buffer(&view->surface_tree->node,
			set_buffer_opacity, &opacity);
	}
	sweets_border_set_opacity(view, opacity);
}

static bool should_track_open(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		!sweets_workspace_is_visible(view->workspace)) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	bool effect = config->anim_window_open_enabled &&
		      config->anim_window_open_ms > 0;
	bool reveal = config->anim_window_move_enabled &&
		      config->anim_window_move_ms > 0;
	return config->anim_enabled && (effect || reveal);
}

static bool should_fade(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	if (!config->anim_enabled || !config->anim_window_open_enabled ||
		config->anim_window_open_ms <= 0 ||
		config->anim_window_open_type != SWEETS_ANIM_WINDOW_OPEN_FADE) {
		return false;
	}
	// nothing to watch fade in on a workspace the user is not viewing
	return sweets_workspace_is_visible(view->workspace);
}

static bool should_zoom(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	return config->anim_enabled && config->anim_window_open_enabled &&
	       config->anim_window_open_ms > 0 &&
	       config->anim_window_open_type == SWEETS_ANIM_WINDOW_OPEN_ZOOM &&
	       sweets_workspace_is_visible(view->workspace);
}

void sweets_anim_open_begin(struct sweets_view *view) {
	if (!should_track_open(view)) {
		return;
	}
	const struct sweets_config *config = view->compositor->config;
	bool fade = should_fade(view);
	bool zoom =
		should_zoom(view) && sweets_anim_open_zoom_begin(view,
					     sweets_anim_open_target_box(view));
	bool reveal = config->anim_enabled &&
		      config->anim_window_move_enabled &&
		      config->anim_window_move_ms > 0;
	if (!fade && !zoom && !reveal) {
		return;
	}

	set_window_opacity(view, fade || zoom ? 0.0f : 1.0f);
	view->open_anim.active = true;
	view->open_anim.layout_reveal = false;
	sweets_timer_start(&view->open_anim.start);
	if (view->workspace->output != NULL) {
		wlr_output_schedule_frame(view->workspace->output->wlr_output);
	}
	if (fade || zoom) {
		sweets_trace_reveal("open-%s begin dur=%dms",
			zoom ? "zoom" : "fade", config->anim_window_open_ms);
	}
}

static void finish_open(struct sweets_view *view) {
	sweets_anim_open_zoom_finish(view);
	set_window_opacity(view, 1.0f);
	sweets_anim_open_restore_geometry(view);
	view->open_anim.active = false;
	view->open_anim.layout_reveal = false;
}

bool sweets_anim_open_begin_layout_reveal(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		view->scene_tree == NULL || view->scene_tree->node.enabled) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	if (!config->anim_enabled || !config->anim_window_move_enabled ||
		config->anim_window_move_ms <= 0 ||
		!sweets_workspace_is_visible(view->workspace)) {
		return false;
	}

	struct wlr_box visible;
	if (!sweets_anim_open_coordinated_box(view, &visible)) {
		return false;
	}

	set_window_opacity(view, 1.0f);
	view->open_anim.active = true;
	view->open_anim.layout_reveal = true;
	sweets_timer_start(&view->open_anim.start);
	sweets_anim_open_apply_mask(view, visible);
	if (view->workspace->output != NULL) {
		wlr_output_schedule_frame(view->workspace->output->wlr_output);
	}
	sweets_trace_reveal("layout reveal begin");
	return true;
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
		if (!view->open_anim.active) {
			continue;
		}
		bool zoom = sweets_anim_open_zoom_tree(view) != NULL;
		if (zoom && !should_zoom(view)) {
			finish_open(view);
			continue;
		}
		struct wlr_box visible;
		bool coordinated =
			sweets_anim_open_coordinated_box(view, &visible);
		double elapsed =
			sweets_timer_elapsed_ms(&view->open_anim.start);
		double effect_progress =
			sweets_anim_open_effect_progress(elapsed, duration);
		double effect_eased = sweets_bezier_eval(
			&config->anim_window_open_curve, effect_progress);
		if (coordinated) {
			sweets_anim_open_apply_mask(view, visible);
			if (zoom) {
				set_window_opacity(view, 0.0f);
				sweets_anim_open_zoom_apply(view,
					sweets_anim_open_target_box(view),
					effect_eased, &visible);
				any = true;
				continue;
			}
			float opacity = !view->open_anim.layout_reveal &&
							should_fade(view)
						? (float)clamp01(effect_eased)
						: 1.0f;
			if (opacity < view->border_opacity) {
				opacity = view->border_opacity;
			}
			set_window_opacity(view, opacity);
			any = true;
			continue;
		}
		sweets_anim_open_restore_geometry(view);
		if (view->open_anim.layout_reveal) {
			finish_open(view);
			sweets_trace_reveal("layout reveal settle");
			continue;
		}
		if (!zoom && !should_fade(view)) {
			finish_open(view);
			continue;
		}
		if (effect_progress >= 1.0) {
			finish_open(view);
			sweets_trace_reveal(
				"open-%s settle", zoom ? "zoom" : "fade");
			continue;
		}
		if (zoom) {
			set_window_opacity(view, 0.0f);
			sweets_anim_open_zoom_apply(view,
				sweets_anim_open_target_box(view), effect_eased,
				NULL);
			any = true;
			continue;
		}
		float opacity = (float)clamp01(effect_eased);
		if (opacity < view->border_opacity) {
			opacity = view->border_opacity;
		}
		set_window_opacity(view, opacity);
		any = true;
	}
	return any;
}

void sweets_anim_open_forget(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	finish_open(view);
}
