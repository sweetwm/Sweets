#include "anim/layout/cover_policy.h"

#include <wayland-server-core.h>
#include <wlr/types/wlr_scene.h>

#include "layout/arrange/internal.h"
#include "layout/visibility/occlusion.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

bool sweets_layout_cover_entry_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->revealed && view->scene_tree != NULL &&
	       view->scene_tree->node.enabled && !view->close_requested &&
	       !sweets_arrange_view_skips_tiling(compositor, view);
}

bool sweets_layout_cover_leaving_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	return view->revealed && view->scene_tree != NULL &&
	       !view->close_requested &&
	       !sweets_arrange_view_skips_tiling(compositor, view) &&
	       !sweets_layout_view_target_occluded(view);
}

struct sweets_view *sweets_layout_cover_entering_winner(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_layout_cover_entry_candidate(compositor, view) &&
			!sweets_layout_view_target_occluded(view)) {
			return view;
		}
	}
	return NULL;
}

struct sweets_view *sweets_layout_cover_leaving_winner(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	struct sweets_view *winner = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!sweets_layout_cover_leaving_candidate(compositor, view) ||
			!view->scene_tree->node.enabled) {
			continue;
		}
		if (winner == NULL || view->focus_stamp > winner->focus_stamp) {
			winner = view;
		}
	}
	return winner;
}

size_t sweets_layout_cover_target_survivors(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace,
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS]) {
	size_t count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!sweets_layout_cover_entry_candidate(compositor, view) ||
			sweets_layout_view_target_occluded(view)) {
			continue;
		}
		if (count >= SWEETS_LAYOUT_COVER_SURVIVORS) {
			return count + 1;
		}
		survivors[count++] = view;
	}
	return count;
}

size_t sweets_layout_cover_visible_survivors(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace,
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS]) {
	size_t count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!sweets_layout_cover_leaving_candidate(compositor, view) ||
			!view->scene_tree->node.enabled) {
			continue;
		}
		if (count >= SWEETS_LAYOUT_COVER_SURVIVORS) {
			return count + 1;
		}
		survivors[count++] = view;
	}
	return count;
}

bool sweets_layout_cover_non_master_winner(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, struct sweets_view *winner) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		return winner != view &&
		       (view->group == NULL || winner->group != view->group);
	}
	return false;
}
