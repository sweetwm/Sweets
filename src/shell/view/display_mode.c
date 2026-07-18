#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "anim/view/mode_cover.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "layout/layout.h"
#include "scene/border.h"
#include "shell/foreign_toplevel.h"
#include "shell/view/display_mode.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_view_set_mode(
	struct sweets_view *view, enum sweets_view_mode mode) {
	if (view == NULL || view->workspace == NULL || view->mode == mode) {
		return;
	}
	sweets_ws_slide_prepare_view_mutation(view);
	struct sweets_compositor *compositor = view->compositor;
	enum sweets_view_mode old = view->mode;
	if (old == SWEETS_VIEW_NORMAL &&
		(mode == SWEETS_VIEW_MAXIMIZED ||
			mode == SWEETS_VIEW_FULLSCREEN)) {
		sweets_mode_cover_prepare_enter(
			view, mode == SWEETS_VIEW_FULLSCREEN);
	} else if ((old == SWEETS_VIEW_MAXIMIZED ||
			   old == SWEETS_VIEW_FULLSCREEN) &&
		   mode == SWEETS_VIEW_NORMAL) {
		sweets_mode_cover_prepare_restore(view);
	} else if ((old == SWEETS_VIEW_MAXIMIZED ||
			   old == SWEETS_VIEW_FULLSCREEN) &&
		   (mode == SWEETS_VIEW_MAXIMIZED ||
			   mode == SWEETS_VIEW_FULLSCREEN)) {
		sweets_mode_cover_prepare_switch(
			view, mode == SWEETS_VIEW_FULLSCREEN);
	} else {
		sweets_mode_cover_finish(view->workspace, false);
	}

	if (old == SWEETS_VIEW_NORMAL && view->floating) {
		struct wlr_box geo = sweets_view_geometry(view);
		view->saved_x = view->scene_tree->node.x;
		view->saved_y = view->scene_tree->node.y;
		view->saved_w = geo.width;
		view->saved_h = geo.height;
	}

	// Fullscreen owns a protocol bit clients react to
	if (old == SWEETS_VIEW_FULLSCREEN || mode == SWEETS_VIEW_FULLSCREEN) {
		sweets_view_notify_fullscreen(
			view, mode == SWEETS_VIEW_FULLSCREEN);
	}

	// Leaving fullscreen/maximize
	if ((old == SWEETS_VIEW_FULLSCREEN || old == SWEETS_VIEW_MAXIMIZED) &&
		mode == SWEETS_VIEW_NORMAL) {
		view->vacating_cover = true;
	}

	view->mode = mode;
	sweets_border_refresh_capture(view);
	if (mode != SWEETS_VIEW_NORMAL) {
		view->mode_by_client = true;
		view->vacating_cover = false;
	}

	view->pending_dirty = false;
	view->tile_w = 0;
	view->tile_h = 0;

	struct wlr_scene_tree *parent =
		mode == SWEETS_VIEW_FULLSCREEN
			? compositor->fullscreen_tree
			: (view->floating ? sweets_workspace_float_tree(
						    view->workspace)
					  : sweets_workspace_normal_tree(
						    view->workspace));
	wlr_scene_node_reparent(&view->scene_tree->node, parent);
	wlr_scene_node_raise_to_top(&view->scene_tree->node);

	// Back to normal: a floating window restores its free size and
	// position, a tiled window re-tiles through arrange below
	if (mode == SWEETS_VIEW_NORMAL && view->floating) {
		if (view->saved_w > 0 && view->saved_h > 0) {
			struct wlr_box geo = sweets_view_geometry(view);
			struct wlr_box clip = {
				.x = geo.x,
				.y = geo.y,
				.width = view->saved_w,
				.height = view->saved_h,
			};
			wlr_scene_subsurface_tree_set_clip(
				&view->surface_tree->node, &clip);
			// xwayland needs the content origin; xdg ignores x/y
			int border = sweets_border_width(view);
			sweets_view_configure(view,
				(struct wlr_box){.x = view->saved_x + border,
					.y = view->saved_y + border,
					.width = view->saved_w,
					.height = view->saved_h});

			sweets_border_set_content(
				view, view->saved_w, view->saved_h);
		}
		wlr_scene_node_set_position(
			&view->scene_tree->node, view->saved_x, view->saved_y);
	}

	sweets_mode_cover_stage_destination(view->workspace);
	sweets_layout_arrange(compositor);
	view->txn.animation.stage_suppressed = false;
	sweets_mode_cover_maybe_finish(view->workspace);
	sweets_foreign_toplevel_update_state(view);
}

void sweets_view_set_fullscreen(struct sweets_view *view, bool fullscreen) {
	if (view == NULL) {
		return;
	}
	if (!fullscreen && view->mode != SWEETS_VIEW_FULLSCREEN) {
		return;
	}
	view->txn.animation.stage_suppressed = true;
	sweets_view_set_mode(
		view, fullscreen ? SWEETS_VIEW_FULLSCREEN : SWEETS_VIEW_NORMAL);
	view->txn.animation.stage_suppressed = false;
}

void sweets_view_toggle_fullscreen(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	bool entering = view->mode != SWEETS_VIEW_FULLSCREEN;
	sweets_view_set_mode(
		view, entering ? SWEETS_VIEW_FULLSCREEN : SWEETS_VIEW_NORMAL);
	if (entering) {
		view->mode_by_client = false; // user-initiated, may break out
	}
}

void sweets_view_toggle_maximize(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	bool entering = view->mode != SWEETS_VIEW_MAXIMIZED;
	if (entering && !view->floating && view->workspace != NULL &&
		view->workspace->layout == SWEETS_LAYOUT_MONOCLE) {
		return;
	}
	sweets_view_set_mode(
		view, entering ? SWEETS_VIEW_MAXIMIZED : SWEETS_VIEW_NORMAL);
	if (entering) {
		view->mode_by_client = false; // user-initiated, may break out
	}
}

struct sweets_view *sweets_view_workspace_admit(
	struct sweets_workspace *target, struct sweets_view *incoming) {
	struct sweets_view *special =
		sweets_view_workspace_exclusive(target, incoming);
	if (special == NULL) {
		return NULL;
	}
	if (special->mode_by_client) {
		return special;
	}
	sweets_view_set_mode(special, SWEETS_VIEW_NORMAL);
	return NULL;
}
