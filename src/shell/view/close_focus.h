#ifndef SWEETS_CLOSE_FOCUS_H
#define SWEETS_CLOSE_FOCUS_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

struct sweets_close_focus_plan {
	bool active;
	struct sweets_view *target;
};

struct sweets_close_focus_plan sweets_close_focus_prepare(
	struct sweets_view *view);
void sweets_close_focus_apply(struct sweets_compositor *compositor,
	struct sweets_close_focus_plan plan);
void sweets_close_focus_sync_borders(struct sweets_workspace *workspace);
void sweets_close_focus_follow_pointer(struct sweets_workspace *workspace);

#endif
