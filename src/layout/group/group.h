#ifndef SWEETS_LAYOUT_GROUP_H
#define SWEETS_LAYOUT_GROUP_H

#include <stdbool.h>
#include <stddef.h>
#include <wlr/util/box.h>

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

struct sweets_group {
	struct sweets_workspace *workspace;
	size_t member_count;
	struct wlr_box slot; // last arranged slot box; drives the tab strip
	bool implicit;	     // compositor-managed (the monocle whole-workspace
		       // group), not user-created; user actions leave it be
};

void sweets_group_toggle_focused(struct sweets_compositor *compositor);

// Drop every member out of a group (frees it once empty)
void sweets_group_dissolve(struct sweets_group *group);

// Keep the implicit monocle group in sync: on a monocle workspace every tiled
// view joins one implicit group; on any other layout the implicit group is
// dissolved. User-created groups are untouched
void sweets_group_sync_workspace(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

void sweets_group_add(struct sweets_group *group, struct sweets_view *view);

void sweets_group_remove(struct sweets_view *view);

void sweets_group_drag_eject(struct sweets_view *view);

// True if any view on the workspace belongs to a group (a shared tab slot)
bool sweets_group_workspace_has(struct sweets_workspace *workspace);

struct sweets_view *sweets_group_active(struct sweets_group *group);

struct sweets_view *sweets_group_first(struct sweets_group *group);

struct sweets_group *sweets_group_insertion_target(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

void sweets_group_cycle(struct sweets_group *group, int dir);

void sweets_group_cycle_tab(struct sweets_compositor *compositor, int dir);

void sweets_group_move_tab(struct sweets_compositor *compositor, int dir);

void sweets_group_eject_focused(struct sweets_compositor *compositor);

#endif
