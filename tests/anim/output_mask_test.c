#include <assert.h>
#include <wlr/types/wlr_scene.h>

#include "anim/output_mask.h"
#include "compositor/compositor.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void init_output(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	output->compositor = compositor;
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		output->workspaces[i].output = output;
		wl_list_init(&output->workspaces[i].views);
	}
	wl_list_insert(&compositor->outputs, &output->link);
}

static void add_view(struct wlr_scene *scene,
	struct sweets_workspace *workspace, struct sweets_view *view,
	bool moving) {
	view->workspace = workspace;
	view->move_anim.active = moving;
	view->scene_tree = wlr_scene_tree_create(&scene->tree);
	assert(view->scene_tree != NULL);
	wl_list_insert(&workspace->views, &view->link);
}

static void test_other_output_move_is_masked(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_compositor compositor = {0};
	wl_list_init(&compositor.outputs);
	struct sweets_output render = {0};
	struct sweets_output owner = {0};
	init_output(&compositor, &render);
	init_output(&compositor, &owner);

	struct sweets_view moving = {0};
	struct sweets_view zooming = {0};
	struct sweets_view resting = {0};
	struct sweets_view local_move = {0};
	struct sweets_view local_zoom = {0};
	add_view(scene, &owner.workspaces[0], &moving, true);
	add_view(scene, &owner.workspaces[0], &zooming, false);
	zooming.open_anim.zoom_snapshot = wlr_scene_tree_create(&scene->tree);
	assert(zooming.open_anim.zoom_snapshot != NULL);
	add_view(scene, &owner.workspaces[0], &resting, false);
	add_view(scene, &render.workspaces[0], &local_move, true);
	add_view(scene, &render.workspaces[0], &local_zoom, false);
	local_zoom.open_anim.zoom_snapshot =
		wlr_scene_tree_create(&scene->tree);
	assert(local_zoom.open_anim.zoom_snapshot != NULL);

	sweets_anim_output_mask_begin(&render);
	assert(!moving.scene_tree->node.enabled);
	assert(moving.anim_output_masked);
	assert(!zooming.scene_tree->node.enabled);
	assert(!zooming.open_anim.zoom_snapshot->node.enabled);
	assert(zooming.anim_output_masked);
	assert(resting.scene_tree->node.enabled);
	assert(!resting.anim_output_masked);
	assert(local_move.scene_tree->node.enabled);
	assert(!local_move.anim_output_masked);
	assert(local_zoom.scene_tree->node.enabled);
	assert(local_zoom.open_anim.zoom_snapshot->node.enabled);
	assert(!local_zoom.anim_output_masked);

	sweets_anim_output_mask_end(&render);
	assert(moving.scene_tree->node.enabled);
	assert(!moving.anim_output_masked);
	assert(zooming.scene_tree->node.enabled);
	assert(zooming.open_anim.zoom_snapshot->node.enabled);
	assert(!zooming.anim_output_masked);
	assert(resting.scene_tree->node.enabled);
	assert(local_move.scene_tree->node.enabled);

	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_workspace_slide_mask_is_preserved(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_compositor compositor = {0};
	wl_list_init(&compositor.outputs);
	struct sweets_output render = {0};
	struct sweets_output owner = {0};
	init_output(&compositor, &render);
	init_output(&compositor, &owner);
	owner.ws_slide.active = true;
	owner.ws_slide.out_index = 0;
	owner.ws_slide.in_index = 1;

	struct sweets_view outgoing = {0};
	struct sweets_view incoming = {0};
	add_view(scene, &owner.workspaces[0], &outgoing, false);
	add_view(scene, &owner.workspaces[1], &incoming, false);

	sweets_anim_output_mask_begin(&render);
	assert(!outgoing.scene_tree->node.enabled);
	assert(!incoming.scene_tree->node.enabled);
	assert(outgoing.anim_output_masked);
	assert(incoming.anim_output_masked);

	sweets_anim_output_mask_end(&render);
	assert(outgoing.scene_tree->node.enabled);
	assert(incoming.scene_tree->node.enabled);
	assert(!outgoing.anim_output_masked);
	assert(!incoming.anim_output_masked);

	wlr_scene_node_destroy(&scene->tree.node);
}

int main(void) {
	test_other_output_move_is_masked();
	test_workspace_slide_mask_is_preserved();
	return 0;
}
