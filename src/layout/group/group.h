#ifndef SWEETS_LAYOUT_GROUP_H
#define SWEETS_LAYOUT_GROUP_H

#include <stddef.h>
#include <wlr/util/box.h>

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

struct sweets_group {
	struct sweets_workspace *workspace;
	size_t member_count;
	struct wlr_box slot; // last arranged slot box; drives the tab strip
};

void sweets_group_toggle_focused(struct sweets_compositor *compositor);

void sweets_group_add(struct sweets_group *group, struct sweets_view *view);

void sweets_group_remove(struct sweets_view *view);

struct sweets_view *sweets_group_active(struct sweets_group *group);

struct sweets_view *sweets_group_first(struct sweets_group *group);

struct sweets_group *sweets_group_insertion_target(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

// Move focus to the next (dir >= 0) or previous tab within the focused window's
// group, wrapping; no-op unless the focused window is in a multi-member group
void sweets_group_cycle_tab(struct sweets_compositor *compositor, int dir);

// Reorder the focused tab one step within its group (wrapping), no-op otherwise
void sweets_group_move_tab(struct sweets_compositor *compositor, int dir);

// Pull the focused window out of its group into its own tile, keeping focus
void sweets_group_eject_focused(struct sweets_compositor *compositor);

#endif
