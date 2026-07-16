#ifndef SWEETS_ANIM_VIEW_MODE_COVER_INTERNAL_H
#define SWEETS_ANIM_VIEW_MODE_COVER_INTERNAL_H

#include <stdbool.h>
#include <time.h>
#include <wlr/util/box.h>

struct sweets_cover_snapshot;
struct sweets_view;
struct sweets_workspace;

enum mode_cover_layer_kind {
	MODE_COVER_NORMAL,
	MODE_COVER_FLOATING,
	MODE_COVER_LAYER_COUNT,
};

struct sweets_mode_cover;

struct mode_cover_layer {
	struct sweets_cover_snapshot *snapshot;
	struct sweets_mode_cover *cover;
	bool floating;
};

struct sweets_mode_cover {
	struct sweets_workspace *workspace;
	struct sweets_view *survivor;
	struct mode_cover_layer layers[MODE_COVER_LAYER_COUNT];
	struct wlr_box start_box;
	struct wlr_box bounds;
	struct timespec started_at;
	int start_border;
	bool restore_members;
	bool include_floating;
	bool capture_pending;
	bool destination_selected;
};

void sweets_mode_cover_capture_source(struct sweets_mode_cover *cover);

void sweets_mode_cover_hold_tiled(struct sweets_mode_cover *cover);

void sweets_mode_cover_select_destination(struct sweets_mode_cover *cover);

void sweets_mode_cover_capture_destination(struct sweets_mode_cover *cover);

void sweets_mode_cover_update_layers(struct sweets_mode_cover *cover);

void sweets_mode_cover_finish_layers(
	struct sweets_mode_cover *cover, bool restore_members);

#endif
