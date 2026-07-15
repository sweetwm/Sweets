#include "layout/group/group.h"

#include <stdlib.h>
#include <wayland-server-core.h>

#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "layout/layout.h"
#include "shell/view/view.h"
#include "util/list.h"
#include "workspace/workspace.h"

// Fill `out` with a group's members in tab (view-list) order; returns the count
static int collect(
	struct sweets_group *group, struct sweets_view **out, int cap) {
	int n = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &group->workspace->views, link) {
		if (view->group == group && n < cap) {
			out[n++] = view;
		}
	}
	return n;
}

static int index_of(struct sweets_view **arr, int n, struct sweets_view *v) {
	for (int i = 0; i < n; i++) {
		if (arr[i] == v) {
			return i;
		}
	}
	return -1;
}

// The focused window if it is part of a multi-member group, else NULL
static struct sweets_view *focused_group_member(
	struct sweets_compositor *compositor) {
	struct sweets_view *focus = sweets_view_focused(compositor);
	if (focus == NULL || focus->group == NULL ||
		focus->group->member_count < 2) {
		return NULL;
	}
	return focus;
}

// Members of `focus`'s group with the focused index; NULL on empty/alloc fail
static struct sweets_view **group_members(
	struct sweets_view *focus, int *count, int *focus_index) {
	struct sweets_group *group = focus->group;
	struct sweets_view **members = (struct sweets_view **)calloc(
		group->member_count, sizeof(*members));
	if (members == NULL) {
		return NULL;
	}
	*count = collect(group, members, (int)group->member_count);
	*focus_index = index_of(members, *count, focus);
	return members;
}

static int step_index(int i, int dir, int n) {
	int step = dir < 0 ? -1 : 1;
	return ((i + step) % n + n) % n;
}

void sweets_group_cycle(struct sweets_group *group, int dir) {
	if (group == NULL || group->member_count < 2) {
		return;
	}
	struct sweets_view **members = (struct sweets_view **)calloc(
		group->member_count, sizeof(*members));
	if (members == NULL) {
		return;
	}
	int count = collect(group, members, (int)group->member_count);
	// Step from the currently visible (active) tab, so cursor scroll works
	// even when keyboard focus is elsewhere
	int i = index_of(members, count, sweets_group_active(group));
	if (i >= 0 && count > 0) {
		sweets_view_focus(members[step_index(i, dir, count)]);
	}
	free((void *)members);
}

void sweets_group_cycle_tab(struct sweets_compositor *compositor, int dir) {
	struct sweets_view *focus = focused_group_member(compositor);
	if (focus != NULL) {
		sweets_group_cycle(focus->group, dir);
	}
}

void sweets_group_move_tab(struct sweets_compositor *compositor, int dir) {
	struct sweets_view *focus = focused_group_member(compositor);
	if (focus == NULL) {
		return;
	}
	sweets_ws_slide_prepare_view_mutation(focus);
	int count = 0;
	int i = -1;
	struct sweets_view **members = group_members(focus, &count, &i);
	if (members == NULL) {
		return;
	}
	if (i >= 0 && count > 1) {
		int j = step_index(i, dir, count);
		sweets_list_swap(&members[i]->link, &members[j]->link);
		sweets_layout_arrange(compositor);
	}
	free((void *)members);
}

void sweets_group_eject_focused(struct sweets_compositor *compositor) {
	struct sweets_view *focus = sweets_view_focused(compositor);
	if (focus == NULL || focus->group == NULL) {
		return;
	}
	sweets_ws_slide_prepare_view_mutation(focus);
	sweets_group_remove(focus);
	sweets_layout_arrange(compositor);
}
