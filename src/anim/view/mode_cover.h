#ifndef SWEETS_ANIM_VIEW_MODE_COVER_H
#define SWEETS_ANIM_VIEW_MODE_COVER_H

#include <stdbool.h>

struct sweets_view;
struct sweets_workspace;
struct wlr_box;

bool sweets_mode_cover_prepare_maximize(struct sweets_view *view);

void sweets_mode_cover_update(struct sweets_view *view);

bool sweets_mode_cover_start_box(
	const struct sweets_view *view, struct wlr_box *box);

bool sweets_mode_cover_owns_view(const struct sweets_view *view);

void sweets_mode_cover_maybe_finish(struct sweets_workspace *workspace);

void sweets_mode_cover_forget_view(struct sweets_view *view);

void sweets_mode_cover_finish(
	struct sweets_workspace *workspace, bool restore_members);

#endif
