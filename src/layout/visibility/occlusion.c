#include "layout/visibility/occlusion.h"

#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout/cover.h"
#include "anim/view/mode_cover.h"
#include "input/seat/grab.h"
#include "layout/arrange/internal.h"
#include "layout/group/group.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool cover_settled(struct sweets_view *view) {
	return view->revealed && !view->pending_dirty && !view->txn.member &&
	       !view->move_anim.active;
}

static struct sweets_view *monocle_top(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, bool require_settled) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->floating ||
			view->close_requested ||
			view->mode != SWEETS_VIEW_NORMAL ||
			(require_settled && !cover_settled(view)) ||
			sweets_grab_view_moving(compositor, view)) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

static bool deck_tiled(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return !sweets_arrange_view_skips_tiling(compositor, view) &&
	       !view->close_requested;
}

struct deck_vis {
	struct sweets_view *master_view;   // lead of the master slot
	struct sweets_group *master_group; // master slot's group, or NULL
	struct sweets_view *top_view;	   // focused stack entity's lead
	struct sweets_group *top_group;	   // its group, or NULL
};

static bool deck_in_slot(struct sweets_view *view, struct sweets_view *lead,
	struct sweets_group *group) {
	return group != NULL ? view->group == group : view == lead;
}

static void deck_visibility(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, struct deck_vis *out) {
	*out = (struct deck_vis){0};
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (deck_tiled(compositor, view)) {
			out->master_view = view;
			out->master_group = view->group;
			break;
		}
	}
	if (out->master_view == NULL) {
		return;
	}
	// Top stack entity = highest focus_stamp outside the master slot
	struct sweets_view *top = NULL;
	wl_list_for_each (view, &workspace->views, link) {
		if (!deck_tiled(compositor, view) ||
			deck_in_slot(
				view, out->master_view, out->master_group)) {
			continue;
		}
		if (top == NULL || view->focus_stamp > top->focus_stamp) {
			top = view;
		}
	}
	out->top_view = top;
	out->top_group = top != NULL ? top->group : NULL;
}

bool sweets_layout_view_target_occluded(struct sweets_view *view) {
	if (view == NULL || view->workspace == NULL || view->floating ||
		view->mode != SWEETS_VIEW_NORMAL) {
		return false;
	}
	if (view->group != NULL && view != sweets_group_active(view->group)) {
		return true;
	}

	struct sweets_workspace *workspace = view->workspace;
	struct sweets_compositor *compositor = view->compositor;
	if (workspace->layout == SWEETS_LAYOUT_MONOCLE) {
		return view != monocle_top(compositor, workspace, false);
	}
	if (workspace->layout != SWEETS_LAYOUT_DECK) {
		return false;
	}

	struct deck_vis dv;
	deck_visibility(compositor, workspace, &dv);
	return !deck_in_slot(view, dv.master_view, dv.master_group) &&
	       !deck_in_slot(view, dv.top_view, dv.top_group);
}

bool sweets_layout_relayout_inflight(struct sweets_workspace *workspace) {
	if (workspace->relayout_pending ||
		workspace->layout_cover_sync_pending) {
		return true;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->txn.member) {
			return true;
		}
	}
	return false;
}

void sweets_layout_defer_departure(
	struct sweets_view *view, struct sweets_workspace *source) {
	if (view->depart_ws != NULL) {
		view->depart_ws->relayout_pending = false;
		view->depart_ws = NULL;
	}
	if (source == NULL || view->floating ||
		view->mode != SWEETS_VIEW_NORMAL) {
		return;
	}
	if (!sweets_group_workspace_has(source) &&
		source->layout != SWEETS_LAYOUT_MONOCLE &&
		source->layout != SWEETS_LAYOUT_DECK) {
		return;
	}
	view->depart_ws = source;
	source->relayout_pending = true;
}

static void apply_occlusion(struct sweets_workspace *workspace, bool force) {
	if (!force && !sweets_workspace_is_visible(workspace)) {
		return;
	}
	struct sweets_compositor *compositor = workspace->output->compositor;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->vacating_cover && view->mode == SWEETS_VIEW_NORMAL &&
			!view->pending_dirty && !view->txn.member &&
			!view->move_anim.active) {
			view->vacating_cover = false;
		}
	}

	struct sweets_view *fullscreen = NULL;
	struct sweets_view *other = NULL; // settled maximized or still vacating
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized) {
			continue;
		}
		if (view->mode == SWEETS_VIEW_FULLSCREEN &&
			cover_settled(view)) {
			fullscreen = view;
		} else if ((view->mode == SWEETS_VIEW_MAXIMIZED &&
				   cover_settled(view)) ||
			   view->vacating_cover) {
			other = view;
		}
	}
	struct sweets_view *cover = fullscreen != NULL ? fullscreen : other;

	bool monocle = workspace->layout == SWEETS_LAYOUT_MONOCLE;
	bool deck = workspace->layout == SWEETS_LAYOUT_DECK;
	if (cover == NULL &&
		(sweets_group_workspace_has(workspace) || monocle || deck) &&
		sweets_layout_relayout_inflight(workspace)) {
		return;
	}

	// No fullscreen/maximized cover: monocle promotes its top view to cover
	if (cover == NULL && monocle) {
		cover = monocle_top(compositor, workspace, true);
	}

	struct deck_vis dv = {0};
	if (cover == NULL && deck) {
		deck_visibility(compositor, workspace, &dv);
	}

	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->close_requested ||
			!view->revealed) {
			continue;
		}
		if (view->txn.member || view->move_anim.active ||
			sweets_layout_cover_owns_view(view) ||
			sweets_mode_cover_owns_view(view)) {
			continue;
		}
		if (sweets_grab_view_moving(compositor, view)) {
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, true);
			continue;
		}
		bool occluded = cover != NULL && view != cover &&
				(fullscreen != NULL || !view->floating);
		if (view->group != NULL && view->mode == SWEETS_VIEW_NORMAL &&
			!view->floating &&
			view != sweets_group_active(view->group)) {
			occluded = true;
		}
		if (cover == NULL && deck && view->mode == SWEETS_VIEW_NORMAL &&
			!view->floating &&
			!deck_in_slot(view, dv.master_view, dv.master_group) &&
			!deck_in_slot(view, dv.top_view, dv.top_group)) {
			occluded = true;
		}
		wlr_scene_node_set_enabled(&view->scene_tree->node, !occluded);
	}
}

void sweets_layout_apply_occlusion(struct sweets_workspace *workspace) {
	apply_occlusion(workspace, false);
}

void sweets_layout_apply_occlusion_forced(struct sweets_workspace *workspace) {
	apply_occlusion(workspace, true);
}
