#ifndef SWEETS_SAVED_BUFFER_H
#define SWEETS_SAVED_BUFFER_H

#include <stdbool.h>

struct sweets_view;

// Freeze a view's surface content at its current geometry by snapshotting it
// and hiding the live surface. Lets layout reconfigure the client while the
// last good frame stays on screen, so a not-yet-resized buffer never shows.
// No-op if a snapshot is already held; returns false on allocation failure
bool sweets_view_save_buffer(struct sweets_view *view);

void sweets_view_clip_saved_buffer(
	struct sweets_view *view, int width, int height);

// Drop the frozen snapshot and show the live surface again. Safe if none held
void sweets_view_remove_saved_buffer(struct sweets_view *view);

bool sweets_view_has_saved_buffer(struct sweets_view *view);

#endif
