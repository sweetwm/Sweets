#ifndef SWEETS_SCENE_SNAPSHOT_H
#define SWEETS_SCENE_SNAPSHOT_H

struct wlr_scene_node;
struct wlr_scene_tree;

// Capture a stable copy of visible scene buffers under parent.
struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent);

#endif
