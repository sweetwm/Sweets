#ifndef SWEETS_SCENE_SNAPSHOT_INTERNAL_H
#define SWEETS_SCENE_SNAPSHOT_INTERNAL_H

#include <pixman.h>
#include <stdbool.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_scene.h>

enum sweets_snapshot_item_type {
	SWEETS_SNAPSHOT_ITEM_BUFFER,
	SWEETS_SNAPSHOT_ITEM_RECT,
};

struct sweets_snapshot_item {
	struct wl_list link;
	enum sweets_snapshot_item_type type;
	struct wlr_scene_node *node;
	int x, y, width, height;
	struct wlr_fbox source;
	pixman_region32_t opaque;
	float base_opacity;  // buffer opacity as captured
	float base_color[4]; // rect color as captured
	bool rounded;
	struct wlr_box corner_box; // captured snapshot coordinates
	float corner_radius;
	float border_width;
	bool rounded_border_underlay;
};

struct sweets_snapshot_state {
	const void *marker;
	struct wlr_scene_node *node;
	struct wl_list items;
	struct wl_listener destroy;
};

struct sweets_snapshot_state *sweets_scene_snapshot_state(
	struct wlr_scene_tree *snapshot);

#endif
