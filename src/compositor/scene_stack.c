#include "compositor/scene_stack.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "workspace/special.h"

static bool create_tree(struct wlr_scene_tree *parent,
	struct wlr_scene_tree **tree, const char *name) {
	*tree = wlr_scene_tree_create(parent);
	if (*tree != NULL) {
		return true;
	}
	wlr_log(WLR_ERROR, "failed to create %s scene tree", name);
	return false;
}

bool sweets_scene_stack_init(struct sweets_compositor *compositor) {
	struct wlr_scene_tree *root = &compositor->scene->tree;
	if (!create_tree(
		    root, &compositor->layer_trees[0], "background layer") ||
		!create_tree(
			root, &compositor->layer_trees[1], "bottom layer") ||
		!create_tree(root, &compositor->normal_tree, "normal") ||
		!create_tree(root, &compositor->float_tree, "floating") ||
		!create_tree(root, &compositor->layer_trees[2], "top layer")) {
		return false;
	}
	if (!sweets_special_workspace_init(compositor)) {
		wlr_log(WLR_ERROR, "failed to create special workspace scene");
		return false;
	}
	if (!create_tree(root, &compositor->layer_trees[3], "overlay layer") ||
		!create_tree(
			root, &compositor->layer_popup_tree, "layer popup") ||
		!create_tree(
			root, &compositor->fullscreen_tree, "fullscreen") ||
		!create_tree(root, &compositor->unmanaged_tree, "unmanaged") ||
		!create_tree(
			root, &compositor->session_lock_tree, "session lock")) {
		return false;
	}
	wlr_scene_node_set_enabled(&compositor->session_lock_tree->node, false);
	return true;
}
