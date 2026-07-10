#ifndef SWEETS_RESTORE_H
#define SWEETS_RESTORE_H

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

void sweets_view_slot_remember(struct sweets_view *view,
	struct sweets_workspace *source, struct sweets_workspace *heading);

void sweets_view_slot_insert(struct sweets_view *view,
	struct sweets_workspace *target, int dx, int dy);

void sweets_view_slot_forget(
	struct sweets_compositor *compositor, struct sweets_view *gone);

#endif
