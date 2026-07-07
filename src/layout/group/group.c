#include "layout/group/group.h"

#include <stdlib.h>
#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_group_add(struct sweets_group *group, struct sweets_view *view) {
	if (group == NULL || view == NULL || view->group == group) {
		return;
	}
	sweets_group_remove(view);
	view->group = group;
	group->member_count++;
}

void sweets_group_remove(struct sweets_view *view) {
	struct sweets_group *group = view->group;
	if (group == NULL) {
		return;
	}
	view->group = NULL;
	if (group->member_count > 0) {
		group->member_count--;
	}
	if (group->member_count == 0) {
		free(group);
	}
}

void sweets_group_drag_eject(struct sweets_view *view) {
	struct sweets_group *group = view->group;
	if (group == NULL) {
		return;
	}
	bool dissolve_remainder = !group->implicit && group->member_count == 2;
	sweets_group_remove(view);
	if (dissolve_remainder) {
		sweets_group_dissolve(group);
	}
}

bool sweets_group_workspace_has(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return false;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->group != NULL) {
			return true;
		}
	}
	return false;
}

struct sweets_view *sweets_group_active(struct sweets_group *group) {
	if (group == NULL || group->workspace == NULL) {
		return NULL;
	}
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &group->workspace->views, link) {
		if (view->group != group) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

struct sweets_view *sweets_group_first(struct sweets_group *group) {
	if (group == NULL || group->workspace == NULL) {
		return NULL;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &group->workspace->views, link) {
		if (view->group == group) {
			return view;
		}
	}
	return NULL;
}

// Only a plain tiled view can anchor grouping; floating/fullscreen opt out
static struct sweets_view *groupable_focus(
	struct sweets_compositor *compositor) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->workspace == NULL || view->floating ||
		view->mode != SWEETS_VIEW_NORMAL || view->minimized) {
		return NULL;
	}
	return view;
}

void sweets_group_dissolve(struct sweets_group *group) {
	if (group == NULL || group->workspace == NULL) {
		return;
	}
	struct sweets_workspace *ws = group->workspace;
	struct sweets_view *view, *tmp;
	wl_list_for_each_safe (view, tmp, &ws->views, link) {
		if (view->group == group) {
			sweets_group_remove(view);
		}
	}
}

void sweets_group_toggle_focused(struct sweets_compositor *compositor) {
	struct sweets_view *view = groupable_focus(compositor);
	// The monocle group is compositor-owned; leave it to the layout
	if (view == NULL || (view->group != NULL && view->group->implicit)) {
		return;
	}
	if (view->group != NULL) {
		sweets_group_dissolve(view->group);
	} else {
		struct sweets_group *group = calloc(1, sizeof(*group));
		if (group == NULL) {
			return;
		}
		group->workspace = view->workspace;
		sweets_group_add(group, view);
	}
	sweets_layout_arrange(compositor);
}

struct sweets_group *sweets_group_insertion_target(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct sweets_view *focus = sweets_view_focused(compositor);
	if (focus == NULL || focus->group == NULL || focus->floating ||
		focus->mode != SWEETS_VIEW_NORMAL) {
		return NULL;
	}
	if (focus->group->workspace != workspace) {
		return NULL;
	}
	return focus->group;
}

static struct sweets_group *find_implicit(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->group != NULL && view->group->implicit) {
			return view->group;
		}
	}
	return NULL;
}

void sweets_group_sync_workspace(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	struct sweets_group *implicit = find_implicit(workspace);
	bool monocle = workspace->layout == SWEETS_LAYOUT_MONOCLE;
	bool deck = workspace->layout == SWEETS_LAYOUT_DECK;
	if (!monocle && !deck) {
		sweets_group_dissolve(implicit);
		return;
	}
	bool master_seen = false;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		if (deck && !master_seen) {
			master_seen = true;
			sweets_group_remove(view);
			continue;
		}
		if (view->group != NULL && view->group->implicit) {
			continue;
		}
		if (implicit == NULL) {
			implicit = calloc(1, sizeof(*implicit));
			if (implicit == NULL) {
				return;
			}
			implicit->workspace = workspace;
			implicit->implicit = true;
		}
		sweets_group_add(implicit, view);
	}
}
