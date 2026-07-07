#include "layout/visibility/occlusion.h"

#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "layout/group/group.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool cover_settled(struct sweets_view *view) {
	return view->revealed && !view->pending_dirty && !view->txn_member;
}

bool sweets_layout_relayout_inflight(struct sweets_workspace *workspace) {
	if (workspace->relayout_pending) {
		return true;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->txn_member) {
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
	// Hold the source's frame only when it has a shared tab slot to re-tab
	if (!sweets_group_workspace_has(source)) {
		return;
	}
	view->depart_ws = source;
	source->relayout_pending = true;
}

void sweets_layout_apply_occlusion(struct sweets_workspace *workspace) {
	if (!sweets_workspace_is_visible(workspace)) {
		return;
	}
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->vacating_cover && view->mode == SWEETS_VIEW_NORMAL &&
			!view->pending_dirty && !view->txn_member) {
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

	if (cover == NULL && sweets_group_workspace_has(workspace) &&
		sweets_layout_relayout_inflight(workspace)) {
		return;
	}

	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->close_requested ||
			!view->revealed) {
			continue;
		}
		if (view->txn_member) {
			continue;
		}
		bool occluded = cover != NULL && view != cover &&
				(fullscreen != NULL || !view->floating);
		if (view->group != NULL && view->mode == SWEETS_VIEW_NORMAL &&
			!view->floating &&
			view != sweets_group_active(view->group)) {
			occluded = true;
		}
		wlr_scene_node_set_enabled(&view->scene_tree->node, !occluded);
	}
}
