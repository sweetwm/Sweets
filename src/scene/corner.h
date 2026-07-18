#ifndef SWEETS_SCENE_CORNER_H
#define SWEETS_SCENE_CORNER_H

#include <pixman.h>
#include <stdbool.h>
#include <wayland-server-protocol.h>

struct sweets_corner_model {
	int width;
	int height;
	int border_width;
	int inner_width;
	int inner_height;
	float outer_radius;
	float inner_radius;
};

struct sweets_corner_render_model {
	float width;
	float height;
	float border_width;
	float outer_radius;
	float inner_radius;
};

struct sweets_corner_model sweets_corner_model_make(
	int width, int height, int border_width, int requested_radius);

bool sweets_corner_model_to_buffer(const struct sweets_corner_model *logical,
	float scale, enum wl_output_transform transform,
	struct sweets_corner_render_model *buffer);

bool sweets_corner_contains_point(
	const struct sweets_corner_model *model, double x, double y);

void sweets_corner_intersect_opaque_region(pixman_region32_t *region,
	const struct sweets_corner_model *model, int x, int y);

#endif
