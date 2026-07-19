#ifndef SWEETS_SCENE_SNAPSHOT_H
#define SWEETS_SCENE_SNAPSHOT_H

struct wlr_scene_node;
struct wlr_scene_tree;
struct wlr_box;

// Capture visible scene buffers under parent
struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent);

// Crop a snapshot in its own coordinate space; NULL restores the capture
void sweets_scene_snapshot_set_clip(
	struct wlr_scene_tree *snapshot, const struct wlr_box *clip);

// Crop pixels while retargeting rounded items to shape
void sweets_scene_snapshot_set_clip_shape(struct wlr_scene_tree *snapshot,
	const struct wlr_box *clip, const struct wlr_box *shape);

// Scale a snapshot from one box into another, optionally clipping the result
void sweets_scene_snapshot_set_box(struct wlr_scene_tree *snapshot,
	const struct wlr_box *source, const struct wlr_box *destination,
	const struct wlr_box *clip);

// Fade the whole snapshot; 1.0 restores the captured buffer/rect state
void sweets_scene_snapshot_set_opacity(
	struct wlr_scene_tree *snapshot, float opacity);

#endif
