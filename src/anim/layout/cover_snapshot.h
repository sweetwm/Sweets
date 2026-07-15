#ifndef SWEETS_ANIM_LAYOUT_COVER_SNAPSHOT_H
#define SWEETS_ANIM_LAYOUT_COVER_SNAPSHOT_H

#include <stdbool.h>
#include <stddef.h>

struct sweets_cover_snapshot;
struct sweets_view;
struct sweets_workspace;
struct wlr_box;
struct wlr_scene_tree;

typedef bool (*sweets_cover_snapshot_member_fn)(
	const struct sweets_view *view, const void *data);

struct sweets_cover_snapshot *sweets_cover_snapshot_capture(
	struct sweets_workspace *workspace, struct wlr_scene_tree *parent,
	const struct wlr_box *bounds, struct sweets_view *const survivors[],
	size_t survivor_count, sweets_cover_snapshot_member_fn member,
	const void *member_data);

void sweets_cover_snapshot_update(struct sweets_cover_snapshot *snapshot);

void sweets_cover_snapshot_restore_members(
	struct sweets_cover_snapshot *snapshot);

void sweets_cover_snapshot_destroy(struct sweets_cover_snapshot *snapshot);

#endif
