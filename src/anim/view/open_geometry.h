#ifndef SWEETS_ANIM_VIEW_OPEN_GEOMETRY_H
#define SWEETS_ANIM_VIEW_OPEN_GEOMETRY_H

#include <stdbool.h>
#include <wlr/util/box.h>

struct sweets_view;

struct wlr_box sweets_anim_open_target_box(struct sweets_view *view);
bool sweets_anim_open_coordinated_box(
	struct sweets_view *view, struct wlr_box *visible, double *progress);
void sweets_anim_open_restore_geometry(struct sweets_view *view);
void sweets_anim_open_apply_mask(
	struct sweets_view *view, struct wlr_box visible);

#endif
