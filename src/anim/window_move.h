#ifndef SWEETS_ANIM_WINDOW_MOVE_H
#define SWEETS_ANIM_WINDOW_MOVE_H

#include <stdbool.h>
#include <wlr/util/box.h>

struct sweets_view;
struct sweets_output;
struct sweets_workspace;

void sweets_anim_move_begin(
	struct sweets_view *view, int fx, int fy, int fw, int fh);

bool sweets_anim_move_tick(struct sweets_output *output);

void sweets_anim_move_finish_workspace(struct sweets_workspace *workspace);

void sweets_anim_move_finish_late_reveal(struct sweets_view *view);

void sweets_anim_move_reapply(struct sweets_view *view);

struct wlr_box sweets_anim_move_visual_box(struct sweets_view *view);

double sweets_anim_move_progress(struct sweets_view *view);

void sweets_anim_move_forget(struct sweets_view *view);

void sweets_anim_move_begin_layout_underlay(struct sweets_view *view);

#endif
