#include <assert.h>
#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout_cover.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool workspace_visible;
static struct sweets_view *snapshot_survivor;
static bool snapshot_included_survivor;

int sweets_border_width(struct sweets_view *view) {
	(void)view;
	return 2;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	if (node == &parent->node) {
		snapshot_included_survivor =
			snapshot_survivor->scene_tree->node.enabled;
	}
	return wlr_scene_tree_create(parent);
}

void sweets_scene_snapshot_set_clip(
	struct wlr_scene_tree *snapshot, const struct wlr_box *clip) {
	(void)snapshot;
	(void)clip;
}

struct wlr_box sweets_reveal_blocker_with_gap(struct wlr_box blocker, int gap) {
	return (struct wlr_box){
		.x = blocker.x - gap,
		.y = blocker.y - gap,
		.width = blocker.width + 2 * gap,
		.height = blocker.height + 2 * gap,
	};
}

bool sweets_workspace_is_visible(const struct sweets_workspace *workspace) {
	(void)workspace;
	return workspace_visible;
}

bool sweets_arrange_view_skips_tiling(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	(void)compositor;
	return view->floating || view->minimized;
}

bool sweets_layout_view_target_occluded(struct sweets_view *view) {
	(void)view;
	return false;
}

static void setup(struct sweets_config *config,
	struct sweets_compositor *compositor, struct sweets_output *output,
	struct sweets_workspace *workspace, struct wlr_scene **scene,
	struct sweets_view views[4], size_t winner_index) {
	*config = (struct sweets_config){
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 250,
	};
	*compositor = (struct sweets_compositor){.config = config};
	*output = (struct sweets_output){
		.compositor = compositor,
		.usable_area = {0, 0, 1200, 800},
	};
	*workspace = (struct sweets_workspace){
		.output = output,
		.layout = SWEETS_LAYOUT_TILE,
	};
	wl_list_init(&workspace->views);
	*scene = wlr_scene_create();
	assert(*scene != NULL);
	workspace->normal_tree = &(*scene)->tree;

	for (size_t i = 0; i < 4; i++) {
		views[i] = (struct sweets_view){
			.compositor = compositor,
			.workspace = workspace,
			.scene_tree = wlr_scene_tree_create(&(*scene)->tree),
			.tile_w = i == 0 ? 500 : 684,
			.tile_h = i == 0 ? 784 : 250,
			.revealed = true,
			.focus_stamp = (uint32_t)(i + 1),
		};
		assert(views[i].scene_tree != NULL);
		wlr_scene_node_set_position(&views[i].scene_tree->node,
			i == 0 ? 8 : 516, i == 0 ? 8 : 8 + (int)i * 258);
		wlr_scene_node_set_enabled(
			&views[i].scene_tree->node, i == winner_index);
		wl_list_insert(workspace->views.prev, &views[i].link);
	}
	snapshot_survivor = &views[winner_index];
	snapshot_included_survivor = false;
	workspace_visible = true;
}

static void cleanup(struct wlr_scene *scene, struct sweets_view views[4]) {
	sweets_layout_cover_finish(views[0].workspace);
	for (size_t i = 0; i < 4; i++) {
		wl_list_remove(&views[i].link);
	}
	wlr_scene_node_destroy(&scene->tree.node);
	snapshot_survivor = NULL;
}

static void test_monocle_to_tile_freezes_final_slots(size_t winner_index) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views,
		winner_index);

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, SWEETS_LAYOUT_TILE));
	assert(workspace.layout_morph_reverse_pending);
	assert(sweets_layout_cover_prepare_staged(&workspace));
	for (size_t i = 0; i < 4; i++) {
		bool frozen = i != winner_index;
		assert(views[i].move_anim_stationary_underlay == frozen);
		assert(views[i].move_anim_partition_underlay == frozen);
	}

	views[winner_index].move_anim_active = true;
	sweets_layout_cover_capture_staged(&workspace);
	assert(!snapshot_included_survivor);
	for (size_t i = 0; i < 4; i++) {
		bool frozen = i != winner_index;
		assert(sweets_layout_cover_owns_view(&views[i]) == frozen);
		assert(views[i].scene_tree->node.enabled == !frozen);
	}

	views[winner_index].move_anim_active = false;
	sweets_layout_cover_maybe_finish(&workspace);
	for (size_t i = 0; i < 4; i++) {
		assert(views[i].scene_tree->node.enabled);
	}
	cleanup(scene, views);
}

static void test_disabled_monocle_to_tile_uses_immediate_path(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 1);
	config.anim_enabled = false;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, SWEETS_LAYOUT_TILE));
	assert(workspace.layout_morph_reverse_pending);
	assert(sweets_layout_cover_prepare_staged(&workspace));
	assert(workspace.layout_cover == NULL);
	for (size_t i = 0; i < 4; i++) {
		assert(!views[i].move_anim_stationary_underlay);
		assert(!views[i].move_anim_partition_underlay);
	}
	cleanup(scene, views);
}

int main(void) {
	test_monocle_to_tile_freezes_final_slots(0);
	test_monocle_to_tile_freezes_final_slots(2);
	test_disabled_monocle_to_tile_uses_immediate_path();
	return 0;
}
