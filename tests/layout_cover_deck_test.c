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
static struct sweets_view *source_survivors[2];
static bool snapshot_included_survivor;
static bool target_deck;

int sweets_border_width(struct sweets_view *view) {
	(void)view;
	return 2;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	if (node == &parent->node) {
		snapshot_included_survivor =
			source_survivors[0]->scene_tree->node.enabled ||
			source_survivors[1]->scene_tree->node.enabled;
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
	return target_deck && view != source_survivors[0] &&
	       view != source_survivors[1];
}

static void setup(struct sweets_config *config,
	struct sweets_compositor *compositor, struct sweets_output *output,
	struct sweets_workspace *workspace, struct wlr_scene **scene,
	struct sweets_view views[6], bool focus_master, bool deck_source) {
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
		.layout = SWEETS_LAYOUT_GRID,
	};
	wl_list_init(&workspace->views);
	*scene = wlr_scene_create();
	assert(*scene != NULL);
	workspace->normal_tree = &(*scene)->tree;

	for (size_t i = 0; i < 6; i++) {
		views[i] = (struct sweets_view){
			.compositor = compositor,
			.workspace = workspace,
			.scene_tree = wlr_scene_tree_create(&(*scene)->tree),
			.tile_w = 380,
			.tile_h = 380,
			.revealed = true,
			.focus_stamp = (uint32_t)(i + 1),
		};
		assert(views[i].scene_tree != NULL);
		wlr_scene_node_set_position(&views[i].scene_tree->node,
			(int)(i % 3) * 400, (int)(i / 3) * 400);
		wlr_scene_node_set_enabled(&views[i].scene_tree->node,
			!deck_source || i == 0 || i == 4);
		wl_list_insert(workspace->views.prev, &views[i].link);
	}
	views[4].focus_stamp = 50;
	if (focus_master) {
		views[0].focus_stamp = 100;
	}
	source_survivors[0] = &views[0];
	source_survivors[1] = &views[4];
	snapshot_included_survivor = false;
	target_deck = false;
	workspace_visible = true;
}

static void cleanup(struct wlr_scene *scene, struct sweets_view views[6]) {
	sweets_layout_cover_finish(views[0].workspace);
	for (size_t i = 0; i < 6; i++) {
		wl_list_remove(&views[i].link);
	}
	wlr_scene_node_destroy(&scene->tree.node);
	source_survivors[0] = NULL;
	source_survivors[1] = NULL;
	target_deck = false;
}

static void test_deck_to_partitioned_freezes_hidden_target_cells(
	enum sweets_layout_kind target, bool focus_master) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[6];
	setup(&config, &compositor, &output, &workspace, &scene, views,
		focus_master, true);
	workspace.layout = target;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_DECK, target));
	assert(workspace.layout_morph_reverse_pending);
	assert(sweets_layout_cover_prepare_staged(&workspace));
	for (size_t i = 0; i < 6; i++) {
		bool underlay = i != 0 && i != 4;
		assert(views[i].move_anim_stationary_underlay == underlay);
		assert(views[i].move_anim_partition_underlay == underlay);
	}

	views[0].move_anim_active = true;
	views[4].move_anim_active = true;
	sweets_layout_cover_capture_staged(&workspace);
	assert(!snapshot_included_survivor);
	assert(sweets_layout_cover_owns_view(&views[2]));
	assert(!views[2].scene_tree->node.enabled);

	views[0].move_anim_active = false;
	sweets_layout_cover_maybe_finish(&workspace);
	assert(sweets_layout_cover_owns_view(&views[2]));
	views[4].move_anim_active = false;
	sweets_layout_cover_maybe_finish(&workspace);
	for (size_t i = 0; i < 6; i++) {
		assert(views[i].scene_tree->node.enabled);
	}
	cleanup(scene, views);
}

static void test_dwindle_to_deck_freezes_losing_branches(bool focus_master) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[6];
	setup(&config, &compositor, &output, &workspace, &scene, views,
		focus_master, false);
	workspace.layout = SWEETS_LAYOUT_DECK;
	target_deck = true;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_DWINDLE, SWEETS_LAYOUT_DECK));
	assert(workspace.layout_cover_sync_pending);
	assert(!snapshot_included_survivor);
	for (size_t i = 0; i < 6; i++) {
		bool underlay = i != 0 && i != 4;
		assert(views[i].move_anim_stationary_underlay == underlay);
		assert(sweets_layout_cover_holds_geometry(&views[i]) ==
			underlay);
	}

	views[0].move_anim_active = true;
	views[4].move_anim_active = true;
	assert(!sweets_layout_cover_take_hidden_sync(&workspace));
	assert(sweets_layout_cover_owns_view(&views[2]));

	views[0].move_anim_active = false;
	sweets_layout_cover_maybe_finish(&workspace);
	assert(sweets_layout_cover_owns_view(&views[2]));
	views[4].move_anim_active = false;
	assert(sweets_layout_cover_take_hidden_sync(&workspace));
	sweets_layout_cover_maybe_finish(&workspace);
	for (size_t i = 0; i < 6; i++) {
		assert(!views[i].move_anim_stationary_underlay);
		assert(views[i].scene_tree->node.enabled == (i == 0 || i == 4));
	}
	cleanup(scene, views);
}

static void test_disabled_deck_to_partitioned_uses_immediate_path(void) {
	const enum sweets_layout_kind targets[] = {
		SWEETS_LAYOUT_GRID,
		SWEETS_LAYOUT_DWINDLE,
	};
	for (size_t target = 0; target < sizeof(targets) / sizeof(targets[0]);
		target++) {
		struct sweets_config config;
		struct sweets_compositor compositor;
		struct sweets_output output;
		struct sweets_workspace workspace;
		struct wlr_scene *scene;
		struct sweets_view views[6];
		setup(&config, &compositor, &output, &workspace, &scene, views,
			false, true);
		config.anim_enabled = false;
		workspace.layout = targets[target];

		assert(sweets_layout_cover_prepare(
			&workspace, SWEETS_LAYOUT_DECK, targets[target]));
		assert(sweets_layout_cover_prepare_staged(&workspace));
		for (size_t i = 0; i < 6; i++) {
			assert(!views[i].move_anim_stationary_underlay);
			assert(!views[i].move_anim_partition_underlay);
		}
		cleanup(scene, views);
	}
}

static void test_disabled_dwindle_to_deck_uses_immediate_path(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[6];
	setup(&config, &compositor, &output, &workspace, &scene, views, false,
		false);
	config.anim_enabled = false;
	workspace.layout = SWEETS_LAYOUT_DECK;
	target_deck = true;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_DWINDLE, SWEETS_LAYOUT_DECK));
	assert(workspace.layout_cover == NULL);
	assert(!workspace.layout_cover_sync_pending);
	for (size_t i = 0; i < 6; i++) {
		assert(!views[i].move_anim_stationary_underlay);
	}
	cleanup(scene, views);
}

int main(void) {
	test_deck_to_partitioned_freezes_hidden_target_cells(
		SWEETS_LAYOUT_GRID, false);
	test_deck_to_partitioned_freezes_hidden_target_cells(
		SWEETS_LAYOUT_DWINDLE, false);
	test_deck_to_partitioned_freezes_hidden_target_cells(
		SWEETS_LAYOUT_DWINDLE, true);
	test_dwindle_to_deck_freezes_losing_branches(false);
	test_dwindle_to_deck_freezes_losing_branches(true);
	test_disabled_deck_to_partitioned_uses_immediate_path();
	test_disabled_dwindle_to_deck_uses_immediate_path();
	return 0;
}
