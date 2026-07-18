#include "compositor/scene_setup.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_output_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "output/management.h"
#include "output/protocols.h"
#include "scene/background.h"
#include "scene/color_management.h"
#include "workspace/special.h"

// --- scene stack ---

static bool create_tree(struct wlr_scene_tree *parent,
	struct wlr_scene_tree **tree, const char *name) {
	*tree = wlr_scene_tree_create(parent);
	if (*tree != NULL) {
		return true;
	}
	wlr_log(WLR_ERROR, "failed to create %s scene tree", name);
	return false;
}

static bool scene_stack_init(struct sweets_compositor *compositor) {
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

// --- scene setup ---

bool sweets_compositor_scene_init(struct sweets_compositor *compositor) {
	compositor->output_layout =
		wlr_output_layout_create(compositor->wl_display);
	if (compositor->output_layout == NULL) {
		wlr_log(WLR_ERROR, "failed to create output layout");
		return false;
	}
	if (wlr_xdg_output_manager_v1_create(compositor->wl_display,
		    compositor->output_layout) == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-output manager");
		return false;
	}
	if (!sweets_output_management_init(compositor)) {
		return false;
	}

	compositor->scene = wlr_scene_create();
	if (compositor->scene == NULL) {
		wlr_log(WLR_ERROR, "failed to create scene");
		return false;
	}
	compositor->scene_layout = wlr_scene_attach_output_layout(
		compositor->scene, compositor->output_layout);
	if (compositor->scene_layout == NULL) {
		wlr_log(WLR_ERROR, "failed to attach scene output layout");
		return false;
	}
	if (!sweets_output_gamma_init(compositor) ||
		!sweets_color_management_init(compositor)) {
		return false;
	}
	if (!sweets_background_create(compositor)) {
		wlr_log(WLR_ERROR, "failed to create background");
		return false;
	}
	return scene_stack_init(compositor);
}
