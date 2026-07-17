#include <assert.h>
#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout/cover.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/group/group.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool workspace_visible;
static bool target_monocle;
static bool target_deck;
static struct sweets_view *target_winner;
static struct sweets_view *target_deck_survivors[2];
static bool deck_snapshot_included_survivor;
static bool snapshot_fails;

int sweets_border_width(struct sweets_view *view) {
	(void)view;
	return 2;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	if (snapshot_fails) {
		return NULL;
	}
	if (target_deck && node == &parent->node) {
		deck_snapshot_included_survivor =
			target_deck_survivors[0]->scene_tree->node.enabled ||
			target_deck_survivors[1]->scene_tree->node.enabled;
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
	if (target_monocle) {
		return view != target_winner;
	}
	return target_deck && view != target_deck_survivors[0] &&
	       view != target_deck_survivors[1];
}

static void append_view(struct sweets_workspace *workspace,
	struct sweets_view *view, struct wlr_scene *scene, int x, int y,
	uint32_t focus_stamp) {
	*view = (struct sweets_view){
		.workspace = workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 400,
		.tile_h = 300,
		.revealed = true,
		.focus_stamp = focus_stamp,
	};
	assert(view->scene_tree != NULL);
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	wl_list_insert(workspace->views.prev, &view->link);
}

static void remove_views(
	struct wlr_scene *scene, struct sweets_view *views, size_t count) {
	if (count > 0) {
		sweets_layout_cover_finish(views[0].workspace);
	}
	for (size_t i = 0; i < count; i++) {
		wl_list_remove(&views[i].link);
	}
	wlr_scene_node_destroy(&scene->tree.node);
	target_winner = NULL;
	target_monocle = false;
	target_deck = false;
	target_deck_survivors[0] = NULL;
	target_deck_survivors[1] = NULL;
	deck_snapshot_included_survivor = false;
	snapshot_fails = false;
}

static void setup(struct sweets_config *config,
	struct sweets_compositor *compositor, struct sweets_output *output,
	struct sweets_workspace *workspace, struct wlr_scene **scene,
	struct sweets_view *views, size_t count) {
	*config = (struct sweets_config){
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 250,
	};
	*compositor = (struct sweets_compositor){.config = config};
	*output = (struct sweets_output){.compositor = compositor};
	*workspace = (struct sweets_workspace){.output = output};
	wl_list_init(&workspace->views);
	*scene = wlr_scene_create();
	assert(*scene != NULL);
	workspace->normal_tree = &(*scene)->tree;
	for (size_t i = 0; i < count; i++) {
		append_view(workspace, &views[i], *scene, (int)i * 400,
			(int)(i % 2) * 300, (uint32_t)(i + 1));
	}
	workspace_visible = true;
}

static void test_grid_to_monocle_holds_losers(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[2];

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_GRID, SWEETS_LAYOUT_MONOCLE));
	for (size_t i = 0; i < 4; i++) {
		assert(views[i].move_anim.stationary_underlay == (i != 2));
		assert(!views[i].move_anim.partition_underlay);
		assert(sweets_layout_cover_holds_geometry(&views[i]) ==
			(i != 2));
	}
	views[2].move_anim.active = true;
	assert(!sweets_layout_cover_take_hidden_sync(&workspace));
	views[2].move_anim.active = false;
	assert(sweets_layout_cover_take_hidden_sync(&workspace));
	assert(!workspace.layout_cover_sync_pending);
	for (size_t i = 0; i < 4; i++) {
		assert(!views[i].move_anim.stationary_underlay);
	}
	remove_views(scene, views, 4);
}

static void test_capture_failure_restores_losers(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[2];
	setup(&config, &compositor, &output, &workspace, &scene, views, 2);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[0];
	snapshot_fails = true;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_GRID, SWEETS_LAYOUT_MONOCLE));
	assert(workspace.layout_cover == NULL);
	assert(views[1].scene_tree->node.enabled);
	remove_views(scene, views, 2);
}

static void test_monocle_to_grid_reveals_final_slots(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_winner = &views[1];
	for (size_t i = 0; i < 4; i++) {
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, i == 1);
	}

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, SWEETS_LAYOUT_GRID));
	assert(workspace.layout_morph_reverse_pending);
	workspace.layout = SWEETS_LAYOUT_GRID;
	assert(sweets_layout_cover_prepare_staged(&workspace));
	for (size_t i = 0; i < 4; i++) {
		assert(views[i].move_anim.stationary_underlay == (i != 1));
		assert(views[i].move_anim.partition_underlay == (i != 1));
	}
	remove_views(scene, views, 4);
}

static void test_grid_to_deck_holds_losers_until_both_survivors_settle(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = SWEETS_LAYOUT_DECK;
	target_deck = true;
	target_deck_survivors[0] = &views[0];
	target_deck_survivors[1] = &views[3];
	config.anim_enabled = false;
	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_GRID, SWEETS_LAYOUT_DECK));
	assert(workspace.layout_cover == NULL);
	config.anim_enabled = true;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_GRID, SWEETS_LAYOUT_DECK));
	assert(workspace.layout_cover != NULL);
	assert(!deck_snapshot_included_survivor);
	for (size_t i = 0; i < 4; i++) {
		bool loser = i == 1 || i == 2;
		assert(views[i].move_anim.stationary_underlay == loser);
		assert(sweets_layout_cover_holds_geometry(&views[i]) == loser);
	}
	views[0].move_anim.active = true;
	views[3].move_anim.active = true;
	assert(!sweets_layout_cover_take_hidden_sync(&workspace));
	views[0].move_anim.active = false;
	sweets_layout_cover_maybe_finish(&workspace);
	assert(workspace.layout_cover != NULL);
	views[3].move_anim.active = false;
	assert(sweets_layout_cover_take_hidden_sync(&workspace));
	sweets_layout_cover_maybe_finish(&workspace);
	assert(workspace.layout_cover == NULL);
	remove_views(scene, views, 4);
}

static void test_deck_to_monocle_holds_visible_partner(size_t winner_index) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[winner_index];
	for (size_t i = 2; i < 4; i++) {
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, false);
	}

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_DECK, SWEETS_LAYOUT_MONOCLE));
	assert(workspace.layout_cover_sync_pending);
	for (size_t i = 0; i < 4; i++) {
		bool partner = i < 2 && i != winner_index;
		assert(views[i].move_anim.stationary_underlay == partner);
	}
	remove_views(scene, views, 4);
}

static void test_monocle_to_deck_keeps_existing_transition(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[3];
	setup(&config, &compositor, &output, &workspace, &scene, views, 3);
	workspace.layout = SWEETS_LAYOUT_DECK;
	target_winner = &views[1];
	wlr_scene_node_set_enabled(&views[0].scene_tree->node, false);
	wlr_scene_node_set_enabled(&views[2].scene_tree->node, false);

	assert(!sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, SWEETS_LAYOUT_DECK));
	assert(!workspace.layout_morph_reverse_pending);
	assert(!sweets_layout_cover_prepare_staged(&workspace));
	remove_views(scene, views, 3);
}

static void test_master_layout_stack_to_monocle_holds_losers(
	enum sweets_layout_kind layout) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[2];

	assert(sweets_layout_cover_prepare(
		&workspace, layout, SWEETS_LAYOUT_MONOCLE));
	assert(workspace.layout_cover_sync_pending);
	for (size_t i = 0; i < 4; i++) {
		assert(views[i].move_anim.stationary_underlay == (i != 2));
	}
	remove_views(scene, views, 4);
}

static void test_master_layout_master_keeps_standard_transition(
	enum sweets_layout_kind layout) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[0];

	assert(!sweets_layout_cover_prepare(
		&workspace, layout, SWEETS_LAYOUT_MONOCLE));
	assert(!workspace.layout_cover_sync_pending);
	for (size_t i = 0; i < 4; i++) {
		assert(!views[i].move_anim.stationary_underlay);
	}
	remove_views(scene, views, 4);
}

static void test_master_layout_grouped_master_keeps_standard_transition(
	enum sweets_layout_kind layout) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	struct sweets_group group = {0};
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	views[0].group = &group;
	views[1].group = &group;
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[1];

	assert(!sweets_layout_cover_prepare(
		&workspace, layout, SWEETS_LAYOUT_MONOCLE));
	assert(!workspace.layout_cover_sync_pending);
	remove_views(scene, views, 4);
}

static void test_monocle_to_master_layout_stack_reveals_final_slots(
	enum sweets_layout_kind layout) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = layout;
	target_winner = &views[2];
	for (size_t i = 0; i < 4; i++) {
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, i == 2);
	}

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, layout));
	assert(workspace.layout_morph_reverse_pending);
	assert(sweets_layout_cover_prepare_staged(&workspace));
	for (size_t i = 0; i < 4; i++) {
		assert(views[i].move_anim.stationary_underlay == (i != 2));
		assert(views[i].move_anim.partition_underlay == (i != 2));
	}
	remove_views(scene, views, 4);
}

static void test_monocle_to_master_layout_master_keeps_standard_transition(
	enum sweets_layout_kind layout) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views, 4);
	workspace.layout = layout;
	target_winner = &views[0];
	for (size_t i = 0; i < 4; i++) {
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, i == 0);
	}

	assert(!sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, layout));
	assert(!workspace.layout_morph_reverse_pending);
	assert(!sweets_layout_cover_prepare_staged(&workspace));
	remove_views(scene, views, 4);
}

static void test_disabled_animation_keeps_immediate_path(void) {
	const enum sweets_layout_kind layouts[] = {
		SWEETS_LAYOUT_GRID,
		SWEETS_LAYOUT_DECK,
	};
	for (size_t i = 0; i < sizeof(layouts) / sizeof(layouts[0]); i++) {
		struct sweets_config config;
		struct sweets_compositor compositor;
		struct sweets_output output;
		struct sweets_workspace workspace;
		struct wlr_scene *scene;
		struct sweets_view views[2];
		setup(&config, &compositor, &output, &workspace, &scene, views,
			2);
		config.anim_enabled = false;
		workspace.layout = SWEETS_LAYOUT_MONOCLE;
		target_monocle = true;
		target_winner = &views[0];

		assert(sweets_layout_cover_prepare(
			&workspace, layouts[i], SWEETS_LAYOUT_MONOCLE));
		assert(!views[0].move_anim.stationary_underlay);
		assert(!views[1].move_anim.stationary_underlay);
		remove_views(scene, views, 2);
	}
}

static void test_disabled_master_layout_stack_keeps_immediate_path(
	enum sweets_layout_kind layout) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[3];
	setup(&config, &compositor, &output, &workspace, &scene, views, 3);
	config.anim_enabled = false;
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &views[2];

	assert(sweets_layout_cover_prepare(
		&workspace, layout, SWEETS_LAYOUT_MONOCLE));
	assert(!workspace.layout_cover_sync_pending);
	for (size_t i = 0; i < 3; i++) {
		assert(!views[i].move_anim.stationary_underlay);
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, i == 2);
	}
	target_monocle = false;
	workspace.layout = layout;
	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, layout));
	assert(workspace.layout_morph_reverse_pending);
	assert(sweets_layout_cover_prepare_staged(&workspace));
	for (size_t i = 0; i < 3; i++) {
		assert(!views[i].move_anim.stationary_underlay);
	}
	remove_views(scene, views, 3);
}

static void test_single_grid_view_needs_no_hidden_sync(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view view;
	setup(&config, &compositor, &output, &workspace, &scene, &view, 1);
	workspace.layout = SWEETS_LAYOUT_MONOCLE;
	target_monocle = true;
	target_winner = &view;

	assert(sweets_layout_cover_prepare(
		&workspace, SWEETS_LAYOUT_GRID, SWEETS_LAYOUT_MONOCLE));
	assert(!workspace.layout_cover_sync_pending);
	assert(!view.move_anim.stationary_underlay);
	remove_views(scene, &view, 1);
}

static void test_referenced_view_forget_aborts_cover(void) {
	for (size_t forgotten = 0; forgotten < 2; forgotten++) {
		struct sweets_config config;
		struct sweets_compositor compositor;
		struct sweets_output output;
		struct sweets_workspace workspace;
		struct wlr_scene *scene;
		struct sweets_view views[3];
		setup(&config, &compositor, &output, &workspace, &scene, views,
			3);
		workspace.layout = SWEETS_LAYOUT_MONOCLE;
		target_monocle = true;
		target_winner = &views[0];

		assert(sweets_layout_cover_prepare(
			&workspace, SWEETS_LAYOUT_GRID, SWEETS_LAYOUT_MONOCLE));
		assert(workspace.layout_cover != NULL);
		assert(workspace.layout_cover_sync_pending);
		sweets_layout_cover_forget_view(&views[forgotten]);
		assert(workspace.layout_cover == NULL);
		assert(!workspace.layout_cover_sync_pending);
		for (size_t i = 0; i < 3; i++) {
			assert(!views[i].move_anim.partition_underlay);
			assert(!views[i].move_anim.stationary_underlay);
		}
		remove_views(scene, views, 3);
	}
}

int main(void) {
	const enum sweets_layout_kind master_layouts[] = {
		SWEETS_LAYOUT_CENTERED_MASTER,
		SWEETS_LAYOUT_DWINDLE,
	};
	test_grid_to_monocle_holds_losers();
	test_capture_failure_restores_losers();
	test_monocle_to_grid_reveals_final_slots();
	test_grid_to_deck_holds_losers_until_both_survivors_settle();
	test_deck_to_monocle_holds_visible_partner(0);
	test_deck_to_monocle_holds_visible_partner(1);
	test_monocle_to_deck_keeps_existing_transition();
	test_disabled_animation_keeps_immediate_path();
	for (size_t i = 0;
		i < sizeof(master_layouts) / sizeof(master_layouts[0]); i++) {
		enum sweets_layout_kind layout = master_layouts[i];
		test_master_layout_stack_to_monocle_holds_losers(layout);
		test_master_layout_master_keeps_standard_transition(layout);
		test_master_layout_grouped_master_keeps_standard_transition(
			layout);
		test_monocle_to_master_layout_stack_reveals_final_slots(layout);
		test_monocle_to_master_layout_master_keeps_standard_transition(
			layout);
		test_disabled_master_layout_stack_keeps_immediate_path(layout);
	}
	test_single_grid_view_needs_no_hidden_sync();
	test_referenced_view_forget_aborts_cover();
	return 0;
}
