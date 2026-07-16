#ifndef SWEETS_ANIM_VIEW_MODE_COVER_H
#define SWEETS_ANIM_VIEW_MODE_COVER_H

#include <stdbool.h>
#include <time.h>

struct sweets_view;
struct sweets_workspace;
struct wlr_box;

bool sweets_mode_cover_prepare_enter(struct sweets_view *view, bool fullscreen);

bool sweets_mode_cover_prepare_restore(struct sweets_view *view);

bool sweets_mode_cover_prepare_switch(
	struct sweets_view *view, bool fullscreen);

void sweets_mode_cover_stage_destination(struct sweets_workspace *workspace);

void sweets_mode_cover_capture_staged(struct sweets_workspace *workspace);

void sweets_mode_cover_update(struct sweets_view *view);

bool sweets_mode_cover_start_box(
	const struct sweets_view *view, struct wlr_box *box);

bool sweets_mode_cover_move_started_at(
	const struct sweets_view *view, struct timespec *started_at);

bool sweets_mode_cover_can_reuse_source(
	struct sweets_view *view, int target_width, int target_height);

bool sweets_mode_cover_owns_view(const struct sweets_view *view);

void sweets_mode_cover_maybe_finish(struct sweets_workspace *workspace);

void sweets_mode_cover_forget_view(struct sweets_view *view);

void sweets_mode_cover_finish(
	struct sweets_workspace *workspace, bool restore_members);

#endif
