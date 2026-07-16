#ifndef SWEETS_ANIM_VIEW_OPEN_ZOOM_H
#define SWEETS_ANIM_VIEW_OPEN_ZOOM_H

#include <stdbool.h>

struct sweets_view;
struct wlr_box;
struct wlr_scene_tree;

bool sweets_anim_open_zoom_begin(
	struct sweets_view *view, struct wlr_box source_box);
void sweets_anim_open_zoom_apply(struct sweets_view *view,
	struct wlr_box target_box, double progress, const struct wlr_box *clip);
void sweets_anim_open_zoom_finish(struct sweets_view *view);
struct wlr_scene_tree *sweets_anim_open_zoom_tree(struct sweets_view *view);

#endif
