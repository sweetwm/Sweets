#include "layout/visibility/occlusion.h"

#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool cover_settled(struct sweets_view *view) {
	return view->revealed && !view->pending_dirty && !view->txn_member;
}

static struct sweets_view *monocle_top(struct sweets_workspace *workspace) {
	struct sweets_view *best = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->floating ||
			view->close_requested ||
			view->mode != SWEETS_VIEW_NORMAL ||
			!cover_settled(view)) {
			continue;
		}
		if (best == NULL || view->focus_stamp > best->focus_stamp) {
			best = view;
		}
	}
	return best;
}

static void deck_stack_top(struct sweets_workspace *workspace,
	struct sweets_view **out_master, struct sweets_view **out_top) {
	struct sweets_view *master = NULL;
	struct sweets_view *top = NULL;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->floating ||
			view->close_requested ||
			view->mode != SWEETS_VIEW_NORMAL ||
			!cover_settled(view)) {
			continue;
		}
		if (master == NULL) {
			master = view;
			continue;
		}
		if (top == NULL || view->focus_stamp > top->focus_stamp) {
			top = view;
		}
	}
	*out_master = master;
	*out_top = top;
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
	if (cover == NULL && workspace->layout == SWEETS_LAYOUT_MONOCLE) {
		cover = monocle_top(workspace);
	}

	// No workspace-wide cover: deck still hides its unfocused stack members
	bool deck = cover == NULL && workspace->layout == SWEETS_LAYOUT_DECK;
	struct sweets_view *deck_master = NULL;
	struct sweets_view *deck_top = NULL;
	if (deck) {
		deck_stack_top(workspace, &deck_master, &deck_top);
	}

	wl_list_for_each (view, &workspace->views, link) {
		if (view->minimized || view->close_requested ||
			!view->revealed) {
			continue;
		}
		// Mid-relayout: leave the old frame in place (live or frozen)
		// and let the transaction set final visibility when geometry
		// lands, otherwise toggling on stale slots flashes on a layout
		// switch
		if (view->txn_member) {
			continue;
		}
		bool occluded;
		if (cover != NULL) {
			occluded = view != cover &&
				   (fullscreen != NULL || !view->floating);
		} else if (deck) {
			occluded = !view->floating &&
				   view->mode == SWEETS_VIEW_NORMAL &&
				   view != deck_master && view != deck_top;
		} else {
			occluded = false;
		}
		wlr_scene_node_set_enabled(&view->scene_tree->node, !occluded);
	}
}
