#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#ifdef SWEETS_RADIUS_SPIKE
#include <wlr/render/wlr_renderer.h>
#endif

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/layout.h"
#include "output/output.h"
#include "scene/border.h"
#include "scene/corner.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

enum {
	BORDER_TOP,
	BORDER_BOTTOM,
	BORDER_LEFT,
	BORDER_RIGHT,
};

#ifdef SWEETS_RADIUS_SPIKE
static bool radius_enabled(struct sweets_view *view, int border_width) {
	if (view->mode == SWEETS_VIEW_FULLSCREEN || view->undecorated ||
		(view->compositor->config->border_width > 0 &&
			border_width == 0) ||
		!view->compositor->renderer->features.rounded_primitives) {
		return false;
	}
	return view->type == SWEETS_VIEW_XDG ||
	       view->type == SWEETS_VIEW_XWAYLAND;
}

static struct sweets_corner_model view_corner_model(
	struct sweets_view *view, int width, int height, int border_width) {
	int requested_radius = radius_enabled(view, border_width)
				       ? view->compositor->config->border_radius
				       : 0;
	return sweets_corner_model_make(
		width, height, border_width, requested_radius);
}

static void set_spike_content_clip(
	struct wlr_scene_tree *tree, const struct sweets_corner_model *corner) {
	if (corner->inner_radius <= 0.0f) {
		wlr_scene_tree_set_rounded_clip(tree, NULL, 0.0f);
		return;
	}
	struct wlr_box clip = {
		.width = corner->inner_width,
		.height = corner->inner_height,
	};
	wlr_scene_tree_set_rounded_clip(tree, &clip, corner->inner_radius);
}
#endif

const char *sweets_border_radius_unsupported_reason(
	const struct sweets_compositor *compositor, int radius) {
	if (radius <= 0) {
		return NULL;
	}
#ifdef SWEETS_RADIUS_SPIKE
	if (!compositor->renderer->features.rounded_primitives) {
		return "border radius is unsupported by the active renderer";
	}
	return NULL;
#else
	(void)compositor;
	return "border radius is unavailable in this Sweets build";
#endif
}

#ifdef SWEETS_RADIUS_SPIKE
static void refresh_workspace_radius(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->surface_tree == NULL || view->txn.member) {
			continue;
		}
		int width = view->tile_w;
		int height = view->tile_h;
		if (width <= 0 || height <= 0) {
			sweets_border_content_size(view, &width, &height);
		}
		sweets_border_set_content(view, width, height);
	}
}
#endif

void sweets_border_refresh_radius(struct sweets_compositor *compositor) {
#ifdef SWEETS_RADIUS_SPIKE
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			refresh_workspace_radius(&output->workspaces[i]);
		}
	}
	refresh_workspace_radius(sweets_special_workspace(compositor));
#else
	(void)compositor;
#endif
}

void sweets_border_refresh_capture(struct sweets_view *view) {
#ifdef SWEETS_RADIUS_SPIKE
	if (view->capture_scene == NULL || view->type != SWEETS_VIEW_XDG ||
		view->xdg_toplevel == NULL) {
		return;
	}
	struct wlr_box geometry = sweets_view_geometry(view);
	if (geometry.width <= 0 || geometry.height <= 0) {
		wlr_scene_tree_set_rounded_clip(
			&view->capture_scene->tree, NULL, 0.0f);
		return;
	}
	int border_width = sweets_border_width(view);
	struct sweets_corner_model corner =
		view_corner_model(view, geometry.width + 2 * border_width,
			geometry.height + 2 * border_width, border_width);
	set_spike_content_clip(&view->capture_scene->tree, &corner);
#else
	(void)view;
#endif
}

int sweets_border_width(struct sweets_view *view) {
	// Fullscreen and explicitly undecorated windows draw edge to edge
	if (view->mode == SWEETS_VIEW_FULLSCREEN || view->undecorated) {
		return 0;
	}
	const struct sweets_config *config = view->compositor->config;
	// Smart borders: a lone tiled window draws edge to edge too
	if (config->smart_borders && sweets_layout_view_is_sole_tiled(view)) {
		return 0;
	}
	return config->border_width;
}

// Base border color for the view's current focus/urgency state
static const float *base_border_color(struct sweets_view *view) {
	const struct sweets_config *config = view->compositor->config;
	if (sweets_view_focused(view->compositor) == view) {
		return config->border_focused;
	}
	return view->urgent ? config->border_urgent : config->border_unfocused;
}

// Apply a logical color, scaled by the whole-window fade. wlroots blends rects
// premultiplied (quad shader outputs color straight, blend GL_ONE/1-src_a), so
// fading means scaling every channel, not just alpha
static void apply_border_color(struct sweets_view *view, const float *color) {
	float o = view->border_opacity;
	float faded[4] = {
		color[0] * o, color[1] * o, color[2] * o, color[3] * o};
	for (int i = 0; i < 4; i++) {
		wlr_scene_rect_set_color(view->border[i], faded);
	}
#ifdef SWEETS_RADIUS_SPIKE
	if (view->rounded_border != NULL) {
		wlr_scene_rect_set_color(view->rounded_border, faded);
	}
#endif
}

bool sweets_border_create(struct sweets_view *view) {
	view->border_opacity = 1.0f;
	const float *color = view->compositor->config->border_unfocused;
	for (int i = 0; i < 4; i++) {
		view->border[i] =
			wlr_scene_rect_create(view->scene_tree, 0, 0, color);
		if (view->border[i] == NULL) {
			for (int j = 0; j < i; j++) {
				wlr_scene_node_destroy(&view->border[j]->node);
				view->border[j] = NULL;
			}
			return false;
		}
	}

#ifdef SWEETS_RADIUS_SPIKE
	view->rounded_border =
		wlr_scene_rect_create(view->scene_tree, 0, 0, color);
	if (view->rounded_border == NULL) {
		for (int i = 0; i < 4; i++) {
			wlr_scene_node_destroy(&view->border[i]->node);
			view->border[i] = NULL;
		}
		return false;
	}
	wlr_scene_rect_set_rounded_border_underlay(view->rounded_border, true);
	wlr_scene_node_lower_to_bottom(&view->rounded_border->node);
	wlr_scene_node_set_enabled(&view->rounded_border->node, false);
#endif

	if (view->surface_tree != NULL) {
		int width = view->compositor->config->border_width;
		wlr_scene_node_set_position(
			&view->surface_tree->node, width, width);
	}
	return true;
}

// Border rects wrap the client content box
void sweets_border_set_content(
	struct sweets_view *view, int content_w, int content_h) {
	int width = sweets_border_width(view);
	int outer_w = 0;
	int outer_h = 0;

	if (content_w < 1) {
		content_w = 1;
	}
	if (content_h < 1) {
		content_h = 1;
	}
	outer_w = content_w + 2 * width;
	outer_h = content_h + 2 * width;

#ifdef SWEETS_RADIUS_SPIKE
	struct sweets_corner_model corner =
		view_corner_model(view, outer_w, outer_h, width);
	bool shaped = corner.outer_radius > 0.0f;
#else
	bool shaped = false;
#endif

	bool enabled = width > 0 && !shaped;
	for (int i = 0; i < 4; i++) {
		wlr_scene_node_set_enabled(&view->border[i]->node, enabled);
	}
	wlr_scene_node_set_position(&view->surface_tree->node, width, width);

#ifdef SWEETS_RADIUS_SPIKE
	bool rounded_border = width > 0 && shaped;
	wlr_scene_node_set_enabled(&view->rounded_border->node, rounded_border);
	if (rounded_border) {
		wlr_scene_rect_set_size(view->rounded_border, outer_w, outer_h);
		wlr_scene_node_set_position(&view->rounded_border->node, 0, 0);
		wlr_scene_rect_set_rounded_border(view->rounded_border,
			corner.outer_radius, (float)corner.border_width);
	}
	set_spike_content_clip(view->surface_tree, &corner);
	sweets_border_refresh_capture(view);
#endif

	if (!enabled) {
		return;
	}

	wlr_scene_rect_set_size(view->border[BORDER_TOP], outer_w, width);
	wlr_scene_node_set_position(&view->border[BORDER_TOP]->node, 0, 0);
	wlr_scene_rect_set_size(view->border[BORDER_BOTTOM], outer_w, width);
	wlr_scene_node_set_position(
		&view->border[BORDER_BOTTOM]->node, 0, outer_h - width);
	wlr_scene_rect_set_size(view->border[BORDER_LEFT], width, content_h);
	wlr_scene_node_set_position(&view->border[BORDER_LEFT]->node, 0, width);
	wlr_scene_rect_set_size(view->border[BORDER_RIGHT], width, content_h);
	wlr_scene_node_set_position(
		&view->border[BORDER_RIGHT]->node, outer_w - width, width);
}

static int imax(int a, int b) {
	return a > b ? a : b;
}

static int imin(int a, int b) {
	return a < b ? a : b;
}

void sweets_border_content_size(struct sweets_view *view, int *w, int *h) {
	struct wlr_box geo = sweets_view_geometry(view);
	*w = imax(1, geo.width);
	*h = imax(1, geo.height);
}

static void clamp_border_rect(struct wlr_scene_rect *rect, int rx, int ry,
	int rw, int rh, struct wlr_box vis) {
	int x0 = imax(rx, vis.x);
	int y0 = imax(ry, vis.y);
	int x1 = imin(rx + rw, vis.x + vis.width);
	int y1 = imin(ry + rh, vis.y + vis.height);
	if (x1 <= x0 || y1 <= y0) {
		wlr_scene_node_set_enabled(&rect->node, false);
		return;
	}
	wlr_scene_node_set_enabled(&rect->node, true);
	wlr_scene_rect_set_size(rect, x1 - x0, y1 - y0);
	wlr_scene_node_set_position(&rect->node, x0, y0);
}

void sweets_border_clip(struct sweets_view *view, int content_w, int content_h,
	struct wlr_box vis) {
	int width = sweets_border_width(view);
	if (width <= 0) {
		return;
	}
	int outer_w = content_w + 2 * width;
	int outer_h = content_h + 2 * width;
#ifdef SWEETS_RADIUS_SPIKE
	struct sweets_corner_model corner =
		view_corner_model(view, outer_w, outer_h, width);
	if (corner.outer_radius > 0.0f) {
		for (int i = 0; i < 4; i++) {
			wlr_scene_node_set_enabled(
				&view->border[i]->node, false);
		}
		struct wlr_box outer = {.width = outer_w, .height = outer_h};
		struct wlr_box visible;
		bool enabled = wlr_box_intersection(&visible, &outer, &vis);
		wlr_scene_node_set_enabled(
			&view->rounded_border->node, enabled);
		if (!enabled) {
			return;
		}
		wlr_scene_node_set_position(
			&view->rounded_border->node, visible.x, visible.y);
		wlr_scene_rect_set_size(
			view->rounded_border, visible.width, visible.height);
		struct wlr_box shape = {
			.x = -visible.x,
			.y = -visible.y,
			.width = outer_w,
			.height = outer_h,
		};
		wlr_scene_rect_set_rounded_border_box(view->rounded_border,
			&shape, corner.outer_radius,
			(float)corner.border_width);
		return;
	}
#endif
	clamp_border_rect(view->border[BORDER_TOP], 0, 0, outer_w, width, vis);
	clamp_border_rect(view->border[BORDER_BOTTOM], 0, outer_h - width,
		outer_w, width, vis);
	clamp_border_rect(
		view->border[BORDER_LEFT], 0, width, width, content_h, vis);
	clamp_border_rect(view->border[BORDER_RIGHT], outer_w - width, width,
		width, content_h, vis);
}

void sweets_border_set_focused(struct sweets_view *view, bool focused) {
	const struct sweets_config *config = view->compositor->config;
	// Focused wins; an unfocused window demanding attention shows urgent
	const float *color = focused	    ? config->border_focused
			     : view->urgent ? config->border_urgent
					    : config->border_unfocused;
	apply_border_color(view, color);
}

// Whole-window fade: scale border alpha, keeping the logical color intact
void sweets_border_set_opacity(struct sweets_view *view, float opacity) {
	view->border_opacity = opacity;
	apply_border_color(view, base_border_color(view));
}
