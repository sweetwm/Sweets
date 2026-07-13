#include "anim/window_open.h"

#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>

#include "anim/bezier.h"
#include "anim/reveal_geometry.h"
#include "anim/window_move.h"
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

static bool should_track_open(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL ||
		!sweets_workspace_is_visible(view->workspace)) {
		return false;
	}
	const struct sweets_config *config = view->compositor->config;
	bool fade = config->anim_window_open_enabled &&
		    config->anim_window_open_ms > 0;
	bool reveal = config->anim_window_move_enabled &&
		      config->anim_window_move_ms > 0;
	return config->anim_enabled && (fade || reveal);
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
	if (!should_track_open(view)) {
		return;
	}
	const struct sweets_config *config = view->compositor->config;

	set_window_opacity(
		view, sweets_anim_open_should_fade(view) ? 0.0f : 1.0f);
	view->open_anim_active = true;
	view->open_anim_layout_reveal = false;
	sweets_timer_start(&view->open_anim_start);
	if (view->workspace->output != NULL) {
		wlr_output_schedule_frame(view->workspace->output->wlr_output);
	}
	sweets_trace_reveal(
		"open-fade begin dur=%dms", config->anim_window_open_ms);
}

static void open_content_size(struct sweets_view *view, int *w, int *h) {
	*w = view->tile_w;
	*h = view->tile_h;
	if (view->floating || *w <= 0 || *h <= 0) {
		sweets_border_content_size(view, w, h);
	}
}

static struct wlr_box target_outer_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	int content_w, content_h;
	open_content_size(view, &content_w, &content_h);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = content_w + 2 * border,
		.height = content_h + 2 * border,
	};
}

static bool coordinated_visible_box(
	struct sweets_view *view, struct wlr_box *visible, double *progress) {
	*visible = target_outer_box(view);
	*progress = 1.0;
	bool coordinated = false;
	struct sweets_view *other;
	wl_list_for_each (other, &view->workspace->views, link) {
		if (other == view || !other->move_anim_active) {
			continue;
		}
		struct wlr_box blocker = sweets_reveal_blocker_with_gap(
			sweets_anim_move_visual_box(other),
			view->compositor->config->gap_inner);
		struct wlr_box overlap;
		if (!wlr_box_intersection(&overlap, visible, &blocker)) {
			continue;
		}
		coordinated = true;
		double other_progress = sweets_anim_move_progress(other);
		if (other_progress < *progress) {
			*progress = other_progress;
		}
		if (!sweets_reveal_visible_box(*visible, blocker, visible)) {
			*visible = (struct wlr_box){0};
		}
	}
	return coordinated;
}

static void restore_open_geometry(struct sweets_view *view) {
	if (view->surface_tree == NULL) {
		return;
	}
	int content_w, content_h;
	open_content_size(view, &content_w, &content_h);
	wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	sweets_border_set_content(view, content_w, content_h);
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x,
		.y = geo.y,
		.width = content_w,
		.height = content_h,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
}

static void apply_open_mask(struct sweets_view *view, struct wlr_box visible) {
	int border = sweets_border_width(view);
	int content_w, content_h;
	open_content_size(view, &content_w, &content_h);
	struct wlr_box outer = target_outer_box(view);
	visible.x -= outer.x;
	visible.y -= outer.y;
	sweets_border_set_content(view, content_w, content_h);
	sweets_border_clip(view, content_w, content_h, visible);

	struct wlr_box content = {
		.x = border,
		.y = border,
		.width = content_w,
		.height = content_h,
	};
	struct wlr_box content_visible;
	if (!wlr_box_intersection(&content_visible, &content, &visible)) {
		wlr_scene_node_set_enabled(&view->surface_tree->node, false);
		return;
	}
	wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x + content_visible.x - border,
		.y = geo.y + content_visible.y - border,
		.width = content_visible.width,
		.height = content_visible.height,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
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
	double progress;
	if (!coordinated_visible_box(view, &visible, &progress)) {
		return false;
	}

	set_window_opacity(view, 1.0f);
	view->open_anim_active = true;
	view->open_anim_layout_reveal = true;
	sweets_timer_start(&view->open_anim_start);
	apply_open_mask(view, visible);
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
		if (!view->open_anim_active) {
			continue;
		}
		struct wlr_box visible;
		double coordinated_progress;
		if (coordinated_visible_box(
			    view, &visible, &coordinated_progress)) {
			apply_open_mask(view, visible);
			float opacity =
				!view->open_anim_layout_reveal &&
						sweets_anim_open_should_fade(
							view)
					? (float)clamp01(coordinated_progress)
					: 1.0f;
			if (opacity < view->border_opacity) {
				opacity = view->border_opacity;
			}
			set_window_opacity(view, opacity);
			any = true;
			continue;
		}
		restore_open_geometry(view);
		if (view->open_anim_layout_reveal) {
			view->open_anim_active = false;
			view->open_anim_layout_reveal = false;
			sweets_trace_reveal("layout reveal settle");
			continue;
		}
		if (!sweets_anim_open_should_fade(view)) {
			view->open_anim_active = false;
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
		float opacity = (float)clamp01(eased);
		if (opacity < view->border_opacity) {
			opacity = view->border_opacity;
		}
		set_window_opacity(view, opacity);
		any = true;
	}
	return any;
}

void sweets_anim_open_forget(struct sweets_view *view) {
	if (view == NULL || !view->open_anim_active) {
		return;
	}
	view->open_anim_active = false;
	view->open_anim_layout_reveal = false;
	// restore full opacity so a later remap never inherits a mid-fade value
	set_window_opacity(view, 1.0f);
	restore_open_geometry(view);
}
