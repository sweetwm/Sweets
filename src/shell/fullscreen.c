#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>

#include "compositor.h"
#include "layout/layout.h"
#include "shell/fullscreen.h"
#include "shell/view.h"
#include "workspace/workspace.h"

void sweets_view_set_fullscreen(struct sweets_view *view, bool fullscreen) {
	if (view == NULL || view->workspace == NULL ||
		view->fullscreen == fullscreen) {
		return;
	}
	struct sweets_compositor *compositor = view->compositor;
	view->fullscreen = fullscreen;
	wlr_xdg_toplevel_set_fullscreen(view->xdg_toplevel, fullscreen);

	if (fullscreen) {
		// Remember free geometry so exit can restore a floating window
		if (view->floating) {
			struct wlr_box geo = view->xdg_toplevel->base->geometry;
			view->saved_x = view->scene_tree->node.x;
			view->saved_y = view->scene_tree->node.y;
			view->saved_w = geo.width;
			view->saved_h = geo.height;
		}
		// A deferred tiled relayout no longer applies once fullscreen
		view->pending_dirty = false;
		// Invalidate the cached slot size so arrange always re-sizes
		// the client: a floating window's real buffer bypasses the
		// tiler, so tile_w/tile_h can be stale (e.g. left at a prior
		// fullscreen size)
		view->tile_w = 0;
		view->tile_h = 0;
		wlr_scene_node_reparent(
			&view->scene_tree->node, compositor->fullscreen_tree);
		wlr_scene_node_raise_to_top(&view->scene_tree->node);
	} else {
		wlr_scene_node_reparent(&view->scene_tree->node,
			view->floating ? compositor->float_tree
				       : compositor->normal_tree);
		if (view->floating) {
			// Restore the saved free size and position
			wlr_scene_subsurface_tree_set_clip(
				&view->surface_tree->node, NULL);
			if (view->saved_w > 0 && view->saved_h > 0) {
				wlr_xdg_toplevel_set_size(view->xdg_toplevel,
					view->saved_w, view->saved_h);
			}
			wlr_scene_node_set_position(&view->scene_tree->node,
				view->saved_x, view->saved_y);
			wlr_scene_node_raise_to_top(&view->scene_tree->node);
		}
	}

	sweets_layout_arrange(compositor);
}

void sweets_view_toggle_fullscreen(struct sweets_view *view) {
	if (view == NULL) {
		return;
	}
	sweets_view_set_fullscreen(view, !view->fullscreen);
}
