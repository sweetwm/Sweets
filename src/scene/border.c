#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>
#ifdef SWEETS_RADIUS_SPIKE
#include <wlr/render/wlr_renderer.h>
#endif

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/layout.h"
#include "scene/border.h"
#include "scene/corner.h"
#include "shell/view/view.h"

enum {
	BORDER_TOP,
	BORDER_BOTTOM,
	BORDER_LEFT,
	BORDER_RIGHT,
};

#ifdef SWEETS_RADIUS_SPIKE
#define RADIUS_SPIKE_OUTER 12

static bool spike_enabled(struct sweets_view *view, int border_width) {
	if (border_width <= 0 || view->type != SWEETS_VIEW_XDG ||
		!view->compositor->renderer->features.rounded_primitives) {
		return false;
	}
	return true;
}

static struct sweets_corner_model spike_corner_model(
	struct sweets_view *view, int width, int height, int border_width) {
	int requested_radius =
		spike_enabled(view, border_width) ? RADIUS_SPIKE_OUTER : 0;
	return sweets_corner_model_make(
		width, height, border_width, requested_radius);
}

struct spike_buffer_radius {
	struct wlr_surface *root;
	float radius;
};

static void apply_spike_buffer_radius(
	struct wlr_scene_buffer *buffer, int sx, int sy, void *data) {
	(void)sx;
	(void)sy;
	struct spike_buffer_radius *state = data;
	struct wlr_scene_surface *surface =
		wlr_scene_surface_try_from_buffer(buffer);
	if (surface != NULL && surface->surface == state->root) {
		wlr_scene_buffer_set_corner_radius(buffer, state->radius);
	}
}

static void set_spike_content_radius(
	struct sweets_view *view, float inner_radius) {
	struct spike_buffer_radius state = {
		.root = view->surface,
		.radius = inner_radius,
	};
	wlr_scene_node_for_each_buffer(
		&view->surface_tree->node, apply_spike_buffer_radius, &state);
}
#endif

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
		spike_corner_model(view, outer_w, outer_h, width);
	bool rounded = corner.outer_radius > 0.0f;
#else
	bool rounded = false;
#endif

	bool enabled = width > 0 && !rounded;
	for (int i = 0; i < 4; i++) {
		wlr_scene_node_set_enabled(&view->border[i]->node, enabled);
	}
	wlr_scene_node_set_position(&view->surface_tree->node, width, width);

#ifdef SWEETS_RADIUS_SPIKE
	wlr_scene_node_set_enabled(&view->rounded_border->node, rounded);
	if (rounded) {
		wlr_scene_rect_set_size(view->rounded_border, outer_w, outer_h);
		wlr_scene_node_set_position(&view->rounded_border->node, 0, 0);
		wlr_scene_rect_set_rounded_border(view->rounded_border,
			corner.outer_radius, corner.border_width);
	}
	set_spike_content_radius(view, corner.inner_radius);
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
		spike_corner_model(view, outer_w, outer_h, width);
	if (corner.outer_radius > 0.0f) {
		bool full = vis.x <= 0 && vis.y <= 0 &&
			    vis.x + vis.width >= outer_w &&
			    vis.y + vis.height >= outer_h;
		wlr_scene_node_set_enabled(&view->rounded_border->node, full);
		for (int i = 0; i < 4; i++) {
			wlr_scene_node_set_enabled(
				&view->border[i]->node, false);
		}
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
