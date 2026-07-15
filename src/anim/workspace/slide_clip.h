#ifndef SWEETS_WORKSPACE_SLIDE_CLIP_H
#define SWEETS_WORKSPACE_SLIDE_CLIP_H

#include <wlr/util/box.h>

struct sweets_view;

void sweets_ws_slide_clip_capture(struct sweets_view *view);

void sweets_ws_slide_clip_view(struct sweets_view *view, struct wlr_box output);

#endif
