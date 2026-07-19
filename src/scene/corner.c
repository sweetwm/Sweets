#include <math.h>

#include "scene/corner.h"

static int imax(int a, int b) {
	return a > b ? a : b;
}

static int imin(int a, int b) {
	return a < b ? a : b;
}

struct sweets_corner_model sweets_corner_model_make(
	int width, int height, int border_width, int requested_radius) {
	width = imax(width, 0);
	height = imax(height, 0);
	int smaller = imin(width, height);
	int effective_border = imin(imax(border_width, 0), smaller / 2);
	float max_radius = (float)smaller / 2.0f;
	float outer_radius =
		fminf((float)imax(requested_radius, 0), max_radius);
	float inner_radius =
		fmaxf(outer_radius - (float)effective_border, 0.0f);

	return (struct sweets_corner_model){
		.width = width,
		.height = height,
		.border_width = effective_border,
		.inner_width = width - 2 * effective_border,
		.inner_height = height - 2 * effective_border,
		.outer_radius = outer_radius,
		.inner_radius = inner_radius,
	};
}

static bool transform_swaps_axes(
	enum wl_output_transform transform, bool *swaps) {
	switch (transform) {
	case WL_OUTPUT_TRANSFORM_NORMAL:
	case WL_OUTPUT_TRANSFORM_180:
	case WL_OUTPUT_TRANSFORM_FLIPPED:
	case WL_OUTPUT_TRANSFORM_FLIPPED_180:
		*swaps = false;
		return true;
	case WL_OUTPUT_TRANSFORM_90:
	case WL_OUTPUT_TRANSFORM_270:
	case WL_OUTPUT_TRANSFORM_FLIPPED_90:
	case WL_OUTPUT_TRANSFORM_FLIPPED_270:
		*swaps = true;
		return true;
	}
	return false;
}

bool sweets_corner_model_to_buffer(const struct sweets_corner_model *logical,
	float scale, enum wl_output_transform transform,
	struct sweets_corner_render_model *buffer) {
	*buffer = (struct sweets_corner_render_model){0};
	bool swaps = false;
	if (!isfinite(scale) || scale <= 0.0f ||
		!transform_swaps_axes(transform, &swaps)) {
		return false;
	}

	buffer->width =
		(float)(swaps ? logical->height : logical->width) * scale;
	buffer->height =
		(float)(swaps ? logical->width : logical->height) * scale;
	buffer->border_width = (float)logical->border_width * scale;
	buffer->outer_radius = logical->outer_radius * scale;
	buffer->inner_radius = logical->inner_radius * scale;
	return true;
}

bool sweets_corner_contains_point(
	const struct sweets_corner_model *model, double x, double y) {
	if (x < 0.0 || y < 0.0 || x >= model->width || y >= model->height) {
		return false;
	}
	if (model->outer_radius <= 0.0f) {
		return true;
	}

	double radius = model->outer_radius;
	double center_x = x < radius ? radius : model->width - radius;
	double center_y = y < radius ? radius : model->height - radius;
	if (x >= radius && x < model->width - radius) {
		return true;
	}
	if (y >= radius && y < model->height - radius) {
		return true;
	}

	double dx = x - center_x;
	double dy = y - center_y;
	return dx * dx + dy * dy <= radius * radius;
}

void sweets_corner_intersect_opaque_region(pixman_region32_t *region,
	const struct sweets_corner_model *model, int x, int y) {
	pixman_region32_t shape;
	pixman_region32_init(&shape);
	if (model->width > 0 && model->height > 0) {
		int inset = (int)ceilf(model->outer_radius);
		if (inset == 0) {
			pixman_region32_union_rect(&shape, &shape, x, y,
				model->width, model->height);
		} else {
			int horizontal_width = model->width - 2 * inset;
			int vertical_height = model->height - 2 * inset;
			if (horizontal_width > 0) {
				pixman_region32_union_rect(&shape, &shape,
					x + inset, y, horizontal_width,
					model->height);
			}
			if (vertical_height > 0) {
				pixman_region32_union_rect(&shape, &shape, x,
					y + inset, model->width,
					vertical_height);
			}
		}
	}
	pixman_region32_intersect(region, region, &shape);
	pixman_region32_fini(&shape);
}
