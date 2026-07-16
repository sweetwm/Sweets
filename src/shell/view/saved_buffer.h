#ifndef SWEETS_SAVED_BUFFER_H
#define SWEETS_SAVED_BUFFER_H

#include <stdbool.h>
#include <wlr/util/box.h>

struct sweets_view;

bool sweets_view_save_buffer(struct sweets_view *view);

// Capture a live subtree hidden by an already-disabled view root
bool sweets_view_save_hidden_buffer(struct sweets_view *view);

void sweets_view_clip_saved_buffer(
	struct sweets_view *view, int width, int height);

void sweets_view_clip_saved_buffer_box(
	struct sweets_view *view, struct wlr_box box);

void sweets_view_scale_saved_buffer(
	struct sweets_view *view, int width, int height);

// Drop the frozen snapshot and show the live surface again. Safe if none held
void sweets_view_remove_saved_buffer(struct sweets_view *view);

bool sweets_view_has_saved_buffer(struct sweets_view *view);

#endif
