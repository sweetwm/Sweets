#include "anim/view/open.h"

#include <math.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "anim/bezier.h"
#include "anim/reveal_geometry.h"
#include "anim/view/move.h"
#include "anim/view/open_timing.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/snapshot.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

// --- geometry ---

static void content_size(struct sweets_view *view, int *width, int *height) {
	*width = view->tile_w;
	*height = view->tile_h;
	if (view->floating || *width <= 0 || *height <= 0) {
		sweets_border_content_size(view, width, height);
	}
}

static struct wlr_box target_box(struct sweets_view *view) {
	int border = sweets_border_width(view);
	int width, height;
	content_size(view, &width, &height);
	return (struct wlr_box){
		.x = view->scene_tree->node.x,
		.y = view->scene_tree->node.y,
		.width = width + 2 * border,
		.height = height + 2 * border,
	};
}

static bool coordinated_box(struct sweets_view *view, struct wlr_box *visible) {
	*visible = target_box(view);
	bool coordinated = false;
	struct sweets_view *other;
	wl_list_for_each (other, &view->workspace->views, link) {
		if (other == view || !other->move_anim.active) {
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
		if (!sweets_reveal_visible_box(*visible, blocker, visible)) {
			*visible = (struct wlr_box){0};
		}
	}
	return coordinated;
}

static void restore_geometry(struct sweets_view *view) {
	if (view->surface_tree == NULL) {
		return;
	}
	int width, height;
	content_size(view, &width, &height);
	wlr_scene_node_set_enabled(&view->surface_tree->node, true);
	sweets_border_set_content(view, width, height);
	struct wlr_box geo = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geo.x,
		.y = geo.y,
		.width = width,
		.height = height,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
}

static void apply_mask(struct sweets_view *view, struct wlr_box visible) {
	int border = sweets_border_width(view);
	int width, height;
	content_size(view, &width, &height);
	struct wlr_box outer = target_box(view);
	visible.x -= outer.x;
	visible.y -= outer.y;
	sweets_border_set_content(view, width, height);
	sweets_border_clip(view, width, height, visible);

	struct wlr_box content = {
		.x = border,
		.y = border,
		.width = width,
		.height = height,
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

// --- zoom effect ---

static double clamp_scale(double scale) {
	if (scale < 0.01) {
		return 0.01;
	}
	if (scale > 2.0) {
		return 2.0;
	}
	return scale;
}

static void zoom_finish(struct sweets_view *view) {
	if (view == NULL || view->open_anim.zoom_snapshot == NULL) {
		return;
	}
	wlr_scene_node_destroy(&view->open_anim.zoom_snapshot->node);
	view->open_anim.zoom_snapshot = NULL;
	view->open_anim.zoom_source_box = (struct wlr_box){0};
	view->open_anim.zoom_initial_scale = 0.0f;
}

static bool zoom_begin(struct sweets_view *view, struct wlr_box source_box) {
	zoom_finish(view);
	if (view == NULL || view->scene_tree == NULL ||
		view->scene_tree->node.parent == NULL ||
		source_box.width <= 0 || source_box.height <= 0) {
		return false;
	}
	view->open_anim.zoom_snapshot = sweets_scene_snapshot(
		&view->scene_tree->node, view->scene_tree->node.parent);
	if (view->open_anim.zoom_snapshot == NULL) {
		wlr_log(WLR_ERROR, "failed to capture window-open zoom");
		return false;
	}
	view->open_anim.zoom_source_box = source_box;
	view->open_anim.zoom_initial_scale =
		view->compositor->config->anim_window_open_initial_scale;
	wlr_scene_node_place_above(
		&view->open_anim.zoom_snapshot->node, &view->scene_tree->node);
	return true;
}

static void zoom_apply(struct sweets_view *view, struct wlr_box box,
	double progress, const struct wlr_box *clip) {
	if (view == NULL || view->open_anim.zoom_snapshot == NULL) {
		return;
	}
	double initial = view->open_anim.zoom_initial_scale;
	double scale = clamp_scale(initial + (1.0 - initial) * progress);
	int width = (int)lround(box.width * scale);
	int height = (int)lround(box.height * scale);
	if (width < 1) {
		width = 1;
	}
	if (height < 1) {
		height = 1;
	}
	struct wlr_box destination = {
		.x = box.x + (box.width - width) / 2,
		.y = box.y + (box.height - height) / 2,
		.width = width,
		.height = height,
	};
	sweets_scene_snapshot_set_box(view->open_anim.zoom_snapshot,
		&view->open_anim.zoom_source_box, &destination, clip);
}

static struct wlr_scene_tree *zoom_tree(struct sweets_view *view) {
	return view != NULL ? view->open_anim.zoom_snapshot : NULL;
}

// --- open effect ---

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
	bool zoom = should_zoom(view) && zoom_begin(view, target_box(view));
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
	zoom_finish(view);
	set_window_opacity(view, 1.0f);
	restore_geometry(view);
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
	if (!coordinated_box(view, &visible)) {
		return false;
	}

	set_window_opacity(view, 1.0f);
	view->open_anim.active = true;
	view->open_anim.layout_reveal = true;
	sweets_timer_start(&view->open_anim.start);
	apply_mask(view, visible);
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
		bool zoom = zoom_tree(view) != NULL;
		if (zoom && !should_zoom(view)) {
			finish_open(view);
			continue;
		}
		struct wlr_box visible;
		bool coordinated = coordinated_box(view, &visible);
		double elapsed =
			sweets_timer_elapsed_ms(&view->open_anim.start);
		double effect_progress =
			sweets_anim_open_effect_progress(elapsed, duration);
		double effect_eased = sweets_bezier_eval(
			&config->anim_window_open_curve, effect_progress);
		if (coordinated) {
			apply_mask(view, visible);
			if (zoom) {
				set_window_opacity(view, 0.0f);
				zoom_apply(view, target_box(view), effect_eased,
					&visible);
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
		restore_geometry(view);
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
			zoom_apply(view, target_box(view), effect_eased, NULL);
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
