#include "anim/view/mode_cover_internal.h"

#include <wlr/types/wlr_scene.h>

#include "anim/layout/cover_snapshot.h"
#include "compositor/compositor.h"
#include "layout/visibility/occlusion.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool snapshot_member(const struct sweets_view *view, const void *data) {
	const struct mode_cover_layer *layer = data;
	return view->mode_cover.snapshot_member &&
	       view->floating == layer->floating;
}

static void clear_layer_members(
	struct sweets_mode_cover *cover, bool floating) {
	struct sweets_view *view;
	wl_list_for_each (view, &cover->workspace->views, link) {
		if (view->floating == floating) {
			view->mode_cover.member = false;
			view->mode_cover.snapshot_member = false;
		}
	}
}

static void clear_members(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		view->mode_cover.member = false;
		view->mode_cover.snapshot_member = false;
	}
}

static void set_selected_enabled(
	struct sweets_mode_cover *cover, bool enabled) {
	struct sweets_view *view;
	wl_list_for_each (view, &cover->workspace->views, link) {
		if (view->mode_cover.member && view->scene_tree != NULL) {
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, enabled);
		}
	}
}

static bool eligible_member(
	const struct sweets_mode_cover *cover, const struct sweets_view *view) {
	return view != cover->survivor && view->scene_tree != NULL &&
	       view->revealed && !view->minimized && !view->close_requested &&
	       view->mode == SWEETS_VIEW_NORMAL;
}

static size_t layer_member_count(
	struct sweets_mode_cover *cover, bool floating) {
	size_t count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &cover->workspace->views, link) {
		if (view->mode_cover.snapshot_member &&
			view->floating == floating) {
			count++;
		}
	}
	return count;
}

static struct wlr_scene_tree *layer_tree(
	struct sweets_mode_cover *cover, bool floating) {
	if (floating && cover->workspace->float_tree != NULL) {
		return cover->workspace->float_tree;
	}
	if (!floating && cover->workspace->normal_tree != NULL) {
		return cover->workspace->normal_tree;
	}
	return floating ? cover->survivor->compositor->float_tree
			: cover->survivor->compositor->normal_tree;
}

static void capture_layer(
	struct sweets_mode_cover *cover, enum mode_cover_layer_kind kind) {
	struct mode_cover_layer *layer = &cover->layers[kind];
	if (layer_member_count(cover, layer->floating) == 0) {
		return;
	}
	struct sweets_view *survivors[] = {cover->survivor};
	layer->snapshot = sweets_cover_snapshot_capture(cover->workspace,
		layer_tree(cover, layer->floating), &cover->bounds, survivors,
		1, snapshot_member, layer);
	if (layer->snapshot == NULL) {
		clear_layer_members(cover, layer->floating);
	}
}

static void capture_layers(struct sweets_mode_cover *cover) {
	for (int i = 0; i < MODE_COVER_LAYER_COUNT; i++) {
		capture_layer(cover, (enum mode_cover_layer_kind)i);
	}
}

void sweets_mode_cover_capture_source(struct sweets_mode_cover *cover) {
	struct sweets_view *view;
	wl_list_for_each (view, &cover->workspace->views, link) {
		bool selected = eligible_member(cover, view) &&
				(!view->floating || cover->include_floating) &&
				view->scene_tree->node.enabled;
		view->mode_cover.member = selected;
		view->mode_cover.snapshot_member = selected;
	}
	capture_layers(cover);
}

void sweets_mode_cover_hold_tiled(struct sweets_mode_cover *cover) {
	struct sweets_view *view;
	wl_list_for_each (view, &cover->workspace->views, link) {
		if (!view->floating && eligible_member(cover, view)) {
			view->mode_cover.member = true;
			wlr_scene_node_set_enabled(
				&view->scene_tree->node, false);
		}
	}
}

void sweets_mode_cover_select_destination(struct sweets_mode_cover *cover) {
	struct sweets_view *view;
	wl_list_for_each (view, &cover->workspace->views, link) {
		bool visible =
			view->floating
				? cover->include_floating
				: !sweets_layout_view_target_occluded(view);
		bool selected = eligible_member(cover, view) && visible;
		view->mode_cover.member = selected;
		view->mode_cover.snapshot_member = selected;
	}
	set_selected_enabled(cover, false);
}

void sweets_mode_cover_capture_destination(struct sweets_mode_cover *cover) {
	capture_layers(cover);
}

void sweets_mode_cover_update_layers(struct sweets_mode_cover *cover) {
	for (int i = 0; i < MODE_COVER_LAYER_COUNT; i++) {
		sweets_cover_snapshot_update(cover->layers[i].snapshot);
	}
}

void sweets_mode_cover_finish_layers(
	struct sweets_mode_cover *cover, bool restore_members) {
	if (restore_members && cover->restore_members) {
		set_selected_enabled(cover, true);
	}
	for (int i = 0; i < MODE_COVER_LAYER_COUNT; i++) {
		if (restore_members) {
			sweets_cover_snapshot_restore_members(
				cover->layers[i].snapshot);
		}
		sweets_cover_snapshot_destroy(cover->layers[i].snapshot);
	}
	clear_members(cover->workspace);
}
