#ifndef SWEETS_ANIM_LAYOUT_COVER_SNAPSHOT_H
#define SWEETS_ANIM_LAYOUT_COVER_SNAPSHOT_H

#include <stddef.h>

struct sweets_layout_cover_snapshot;
struct sweets_view;
struct sweets_workspace;

struct sweets_layout_cover_snapshot *sweets_layout_cover_snapshot_capture(
	struct sweets_workspace *workspace,
	struct sweets_view *const survivors[], size_t survivor_count);

void sweets_layout_cover_snapshot_update(
	struct sweets_layout_cover_snapshot *snapshot);

void sweets_layout_cover_snapshot_restore_members(
	struct sweets_layout_cover_snapshot *snapshot);

void sweets_layout_cover_snapshot_destroy(
	struct sweets_layout_cover_snapshot *snapshot);

#endif
