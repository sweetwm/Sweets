#include "shell/navigation/move.h"

#include <stdlib.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/seat/grab.h"
#include "layout/arrange/internal.h"
#include "layout/group/group.h"
#include "layout/layout.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "shell/foreign_toplevel.h"
#include "shell/navigation/direction.h"
#include "shell/view/display_mode.h"
#include "shell/view/view.h"
#include "util/list.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static struct sweets_view *move_cross_monitor(
	struct sweets_compositor *compositor, struct sweets_view *view,
	struct sweets_output *from, int dx, int dy) {
	struct sweets_output *nout =
		sweets_output_in_direction(compositor, from, dx, dy);
	if (nout == NULL) {
		return NULL;
	}
	struct sweets_workspace *target =
		&nout->workspaces[nout->active_workspace];

	sweets_resize_grab_abort(compositor);

	sweets_layout_defer_departure(view, view->workspace);

	sweets_group_remove(view);

	wl_list_remove(&view->link);
	if (dx > 0 || dy > 0) {
		wl_list_insert(&target->views, &view->link);
	} else {
		wl_list_insert(target->views.prev, &view->link);
	}
	view->workspace = target;
	sweets_foreign_toplevel_update_outputs(view);
	sweets_foreign_toplevel_update_state(view);

	struct sweets_view *keep_focus =
		sweets_view_workspace_admit(target, view);

	sweets_output_activate(compositor, nout);
	sweets_layout_arrange(compositor);
	if (keep_focus != NULL) {
		sweets_view_focus(keep_focus);
	}
	return view;
}

static struct sweets_view *tab_order_neighbor(
	struct sweets_compositor *compositor, struct sweets_workspace *ws,
	struct sweets_view *view, bool forward) {
	struct sweets_view *prev = NULL;
	bool seen = false;
	struct sweets_view *iter;
	wl_list_for_each (iter, &ws->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, iter)) {
			continue;
		}
		if (iter == view) {
			if (!forward) {
				return prev;
			}
			seen = true;
			continue;
		}
		if (seen) {
			return iter;
		}
		prev = iter;
	}
	return NULL;
}

static struct sweets_view *relocate_group(struct sweets_compositor *compositor,
	struct sweets_group *group, struct sweets_workspace *target,
	struct sweets_view *focus, int dx, int dy) {
	size_t count = group->member_count;
	struct sweets_view **members =
		(struct sweets_view **)calloc(count, sizeof(*members));
	if (members == NULL) {
		return NULL;
	}
	size_t n = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &focus->workspace->views, link) {
		if (view->group == group && n < count) {
			members[n++] = view;
		}
	}
	if (n == 0) {
		free((void *)members);
		return NULL;
	}

	struct sweets_group *moved = calloc(1, sizeof(*moved));
	if (moved == NULL) {
		free((void *)members);
		return NULL;
	}
	moved->workspace = target;

	struct wl_list *at =
		(dx > 0 || dy > 0) ? &target->views : target->views.prev;
	for (size_t i = 0; i < n; i++) {
		struct sweets_view *m = members[i];
		wl_list_remove(&m->link);
		wl_list_insert(at, &m->link);
		at = &m->link;
		m->workspace = target;
		sweets_foreign_toplevel_update_outputs(m);
		sweets_foreign_toplevel_update_state(m);
		// Drops m from the old group (freed once empty) and joins the
		// new
		sweets_group_add(moved, m);
	}
	free((void *)members);
	return focus;
}

// Carry a user group and its focus to the adjacent monitor, intact
static struct sweets_view *move_group_cross_monitor(
	struct sweets_compositor *compositor, struct sweets_group *group,
	struct sweets_view *focus, struct sweets_output *from, int dx, int dy) {
	struct sweets_output *nout =
		sweets_output_in_direction(compositor, from, dx, dy);
	if (nout == NULL) {
		return NULL;
	}
	struct sweets_workspace *target =
		&nout->workspaces[nout->active_workspace];
	if (target == focus->workspace) {
		return NULL;
	}

	sweets_resize_grab_abort(compositor);
	sweets_layout_defer_departure(focus, focus->workspace);

	struct sweets_view *keep =
		relocate_group(compositor, group, target, focus, dx, dy);
	if (keep == NULL) {
		return NULL;
	}

	struct sweets_view *keep_focus =
		sweets_view_workspace_admit(target, focus);
	sweets_output_activate(compositor, nout);
	sweets_layout_arrange(compositor);
	sweets_view_focus(keep_focus != NULL ? keep_focus : focus);
	return focus;
}

static struct sweets_view *slot_anchor(struct sweets_view *view) {
	if (view->group != NULL && !view->group->implicit) {
		struct sweets_view *first = sweets_group_first(view->group);
		return first != NULL ? first : view;
	}
	return view;
}

struct sweets_view *sweets_view_move_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->floating || view->workspace == NULL) {
		return NULL;
	}
	if (view->mode != SWEETS_VIEW_NORMAL) {
		return NULL;
	}
	struct sweets_output *output = view->workspace->output;
	struct sweets_workspace *ws =
		view->workspace->special
			? view->workspace
			: &output->workspaces[output->active_workspace];
	if (view->workspace != ws) {
		return NULL;
	}

	// In monocle (a whole-workspace group) move reorders the tab strip
	bool monocle_group = view->group != NULL && view->group->implicit;
	struct sweets_view *neighbor =
		monocle_group ? tab_order_neighbor(
					compositor, ws, view, dx > 0 || dy > 0)
			      : sweets_directional_neighbor(ws, view, dx, dy);
	if (neighbor != NULL) {
		// Swap the slots (not the raw views) so a whole group moves as
		// one
		sweets_list_swap(
			&slot_anchor(view)->link, &slot_anchor(neighbor)->link);
		// The layout transaction reveals the swap in one frame
		sweets_layout_arrange(compositor);
		return view;
	}
	if (compositor->config->move_cross_monitor) {
		if (view->workspace->special) {
			return NULL;
		}
		// A user group crosses as a unit
		struct sweets_group *group = view->group;
		if (group != NULL && !group->implicit) {
			return move_group_cross_monitor(
				compositor, group, view, output, dx, dy);
		}
		return move_cross_monitor(compositor, view, output, dx, dy);
	}
	return NULL;
}

struct sweets_view *sweets_view_eject_move_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	struct sweets_view *view = sweets_view_focused(compositor);
	if (view == NULL || view->workspace == NULL) {
		return NULL;
	}
	if (view->group != NULL && !view->group->implicit) {
		sweets_group_drag_eject(view);
	}
	return sweets_view_move_direction(compositor, dx, dy);
}
