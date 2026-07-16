#include <assert.h>
#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "anim/view/mode_cover.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool workspace_visible;
static bool snapshot_fails;
static bool target_hides_hidden;
static bool normal_included_survivor;
static bool normal_included_hidden;
static bool normal_included_member;
static bool floating_included_view;
static int normal_snapshots;
static int floating_snapshots;
static int clip_updates;
static struct wlr_scene_tree *normal_tree;
static struct wlr_scene_tree *floating_tree;
static struct sweets_view *survivor;
static struct sweets_view *hidden;
static struct sweets_view *member;
static struct sweets_view *floating;

int sweets_border_width(struct sweets_view *view) {
	return view->mode == SWEETS_VIEW_FULLSCREEN ? 0 : 2;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	if (snapshot_fails) {
		return NULL;
	}
	if (node == &parent->node && parent == normal_tree) {
		normal_snapshots++;
		normal_included_survivor = survivor->scene_tree->node.enabled;
		normal_included_hidden = hidden->scene_tree->node.enabled;
		normal_included_member = member->scene_tree->node.enabled;
	}
	if (node == &parent->node && parent == floating_tree) {
		floating_snapshots++;
		floating_included_view = floating->scene_tree->node.enabled;
	}
	return wlr_scene_tree_create(parent);
}

void sweets_scene_snapshot_set_clip(
	struct wlr_scene_tree *snapshot, const struct wlr_box *clip) {
	(void)snapshot;
	(void)clip;
	clip_updates++;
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

bool sweets_layout_view_target_occluded(struct sweets_view *view) {
	return target_hides_hidden && view == hidden;
}

void sweets_trace_reveal(const char *fmt, ...) {
	(void)fmt;
}

static void reset_observations(void) {
	snapshot_fails = false;
	target_hides_hidden = false;
	normal_included_survivor = false;
	normal_included_hidden = false;
	normal_included_member = false;
	floating_included_view = false;
	normal_snapshots = 0;
	floating_snapshots = 0;
	clip_updates = 0;
}

static void setup(struct sweets_config *config,
	struct sweets_compositor *compositor, struct sweets_output *output,
	struct sweets_workspace *workspace, struct wlr_scene **scene,
	struct sweets_view views[4]) {
	*config = (struct sweets_config){
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 250,
		.gap_inner = 8,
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
	normal_tree = wlr_scene_tree_create(&(*scene)->tree);
	floating_tree = wlr_scene_tree_create(&(*scene)->tree);
	assert(normal_tree != NULL && floating_tree != NULL);
	workspace->normal_tree = normal_tree;
	workspace->float_tree = floating_tree;

	for (size_t i = 0; i < 4; i++) {
		struct wlr_scene_tree *parent =
			i == 3 ? floating_tree : normal_tree;
		views[i] = (struct sweets_view){
			.compositor = compositor,
			.workspace = workspace,
			.scene_tree = wlr_scene_tree_create(parent),
			.mode = SWEETS_VIEW_NORMAL,
			.tile_w = 500,
			.tile_h = 380,
			.revealed = true,
			.floating = i == 3,
		};
		assert(views[i].scene_tree != NULL);
		wlr_scene_node_set_position(&views[i].scene_tree->node,
			(int)(i % 2) * 600, (int)(i / 2) * 400);
		wl_list_insert(workspace->views.prev, &views[i].link);
	}
	survivor = &views[0];
	member = &views[1];
	hidden = &views[2];
	floating = &views[3];
	wlr_scene_node_set_enabled(&hidden->scene_tree->node, false);
	workspace_visible = true;
	reset_observations();
}

static void cleanup(struct wlr_scene *scene, struct sweets_view views[4]) {
	sweets_mode_cover_finish(views[0].workspace, true);
	for (size_t i = 0; i < 4; i++) {
		wl_list_remove(&views[i].link);
	}
	wlr_scene_node_destroy(&scene->tree.node);
	normal_tree = NULL;
	floating_tree = NULL;
	survivor = NULL;
	member = NULL;
	hidden = NULL;
	floating = NULL;
}

static void test_maximize_captures_only_visible_tiled_members(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	assert(sweets_mode_cover_prepare_enter(&views[0], false));
	assert(workspace.mode_cover != NULL);
	struct timespec started_at = {0};
	assert(sweets_mode_cover_move_started_at(&views[0], &started_at));
	assert(started_at.tv_sec != 0 || started_at.tv_nsec != 0);
	assert(!sweets_mode_cover_move_started_at(&views[1], &started_at));
	assert(normal_snapshots == 1);
	assert(floating_snapshots == 0);
	assert(!normal_included_survivor);
	assert(!normal_included_hidden);
	assert(normal_included_member);
	assert(!views[1].scene_tree->node.enabled);
	assert(views[3].scene_tree->node.enabled);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(!sweets_mode_cover_owns_view(&views[3]));

	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.x == views[0].scene_tree->node.x);
	assert(start.y == views[0].scene_tree->node.y);
	assert(start.width == 500 && start.height == 380);

	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	views[0].move_anim.active = true;
	sweets_mode_cover_update(&views[0]);
	assert(clip_updates >= 8);
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover != NULL);
	views[0].move_anim.active = false;
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover == NULL);
	assert(!views[1].scene_tree->node.enabled);
	assert(views[3].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_fullscreen_captures_tiled_and_floating_layers(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	assert(sweets_mode_cover_prepare_enter(&views[0], true));
	assert(normal_snapshots == 1);
	assert(floating_snapshots == 1);
	assert(normal_included_member);
	assert(floating_included_view);
	assert(!views[1].scene_tree->node.enabled);
	assert(!views[3].scene_tree->node.enabled);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(sweets_mode_cover_owns_view(&views[3]));

	views[0].mode = SWEETS_VIEW_FULLSCREEN;
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover == NULL);
	assert(!views[1].scene_tree->node.enabled);
	assert(!views[3].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_border_only_fullscreen_reuses_source_frame(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	assert(sweets_mode_cover_prepare_enter(&views[0], true));
	views[0].mode = SWEETS_VIEW_FULLSCREEN;
	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.width == 504 && start.height == 384);
	assert(sweets_mode_cover_can_reuse_source(&views[0], 504, 384));
	assert(!sweets_mode_cover_can_reuse_source(&views[0], 505, 384));
	assert(!sweets_mode_cover_can_reuse_source(&views[0], 504, 385));
	cleanup(scene, views);
}

static void test_fullscreen_to_maximize_keeps_tiled_members_hidden(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);
	for (size_t i = 1; i < 4; i++) {
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, false);
	}
	views[0].mode = SWEETS_VIEW_FULLSCREEN;
	views[0].tile_w = 1280;
	views[0].tile_h = 720;

	assert(sweets_mode_cover_prepare_switch(&views[0], false));
	assert(normal_snapshots == 0 && floating_snapshots == 0);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(sweets_mode_cover_owns_view(&views[2]));
	assert(!views[1].mode_cover.snapshot_member);
	assert(!views[2].mode_cover.snapshot_member);
	assert(!sweets_mode_cover_owns_view(&views[3]));
	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.width == 1280 && start.height == 720);

	sweets_mode_cover_finish(&workspace, true);
	assert(!views[1].scene_tree->node.enabled);
	assert(!views[2].scene_tree->node.enabled);
	assert(!views[3].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_maximize_to_fullscreen_freezes_floating_layer(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);
	wlr_scene_node_set_enabled(&views[1].scene_tree->node, false);
	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	views[0].tile_w = 1258;
	views[0].tile_h = 698;

	assert(sweets_mode_cover_prepare_switch(&views[0], true));
	assert(normal_snapshots == 0);
	assert(floating_snapshots == 1);
	assert(floating_included_view);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(!views[1].mode_cover.snapshot_member);
	assert(sweets_mode_cover_owns_view(&views[3]));
	assert(views[3].mode_cover.snapshot_member);
	assert(!views[3].scene_tree->node.enabled);

	sweets_mode_cover_finish(&workspace, true);
	assert(!views[1].scene_tree->node.enabled);
	assert(views[3].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_unmaximize_captures_final_tiled_frame(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);
	wlr_scene_node_set_enabled(&views[1].scene_tree->node, false);
	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	views[0].tile_w = 1180;
	views[0].tile_h = 780;
	target_hides_hidden = true;

	assert(sweets_mode_cover_prepare_restore(&views[0]));
	assert(normal_snapshots == 0);
	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.width == 1180 && start.height == 780);

	views[0].mode = SWEETS_VIEW_NORMAL;
	sweets_mode_cover_stage_destination(&workspace);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(!views[1].scene_tree->node.enabled);
	assert(normal_snapshots == 0);
	sweets_mode_cover_capture_staged(&workspace);
	assert(normal_snapshots == 1);
	assert(floating_snapshots == 0);
	assert(normal_included_member);
	assert(!normal_included_hidden);
	assert(!views[1].scene_tree->node.enabled);
	assert(!views[2].mode_cover.member);
	assert(views[3].scene_tree->node.enabled);

	views[0].move_anim.active = true;
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover != NULL);
	views[0].move_anim.active = false;
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover == NULL);
	assert(views[1].scene_tree->node.enabled);
	assert(!views[2].scene_tree->node.enabled);
	assert(views[3].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_rapid_reverse_hands_off_at_current_visual_box(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	assert(sweets_mode_cover_prepare_enter(&views[0], false));
	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	views[0].move_anim.active = true;
	views[0].move_anim.cur_x = 120;
	views[0].move_anim.cur_y = 90;
	views[0].move_anim.cur_w = 840;
	views[0].move_anim.cur_h = 620;
	views[0].txn.member = true;
	views[1].txn.member = true;

	assert(sweets_mode_cover_prepare_restore(&views[0]));
	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.x == 120 && start.y == 90);
	assert(start.width == 840 && start.height == 620);
	views[0].mode = SWEETS_VIEW_NORMAL;
	sweets_mode_cover_stage_destination(&workspace);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(!views[1].scene_tree->node.enabled);
	sweets_mode_cover_capture_staged(&workspace);
	assert(normal_snapshots == 2);

	assert(sweets_mode_cover_prepare_enter(&views[0], false));
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.x == 120 && start.y == 90);
	assert(start.width == 840 && start.height == 620);
	assert(normal_snapshots == 3);
	assert(!views[1].scene_tree->node.enabled);
	views[0].move_anim.active = false;
	views[0].tile_w = 0;
	views[0].tile_h = 0;
	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	assert(sweets_mode_cover_prepare_restore(&views[0]));
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.x == 120 && start.y == 90);
	assert(start.width == 840 && start.height == 620);
	views[0].txn.member = false;
	views[1].txn.member = false;
	cleanup(scene, views);
}

static void test_unfullscreen_restores_both_destination_layers(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);
	for (size_t i = 1; i < 4; i++) {
		wlr_scene_node_set_enabled(&views[i].scene_tree->node, false);
	}
	views[0].mode = SWEETS_VIEW_FULLSCREEN;
	views[0].tile_w = 1200;
	views[0].tile_h = 800;

	assert(sweets_mode_cover_prepare_restore(&views[0]));
	views[0].mode = SWEETS_VIEW_NORMAL;
	sweets_mode_cover_capture_staged(&workspace);
	assert(normal_snapshots == 1);
	assert(floating_snapshots == 1);
	assert(normal_included_member);
	assert(normal_included_hidden);
	assert(floating_included_view);

	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover == NULL);
	assert(views[1].scene_tree->node.enabled);
	assert(views[2].scene_tree->node.enabled);
	assert(views[3].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_capture_failure_keeps_geometry_fallback(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);
	snapshot_fails = true;

	assert(sweets_mode_cover_prepare_enter(&views[0], false));
	assert(workspace.mode_cover != NULL);
	assert(views[1].scene_tree->node.enabled);
	assert(!views[1].mode_cover.member);
	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.width == 500 && start.height == 380);
	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover == NULL);
	cleanup(scene, views);
}

static void test_disabled_and_busy_paths_are_immediate(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	config.anim_enabled = false;
	assert(!sweets_mode_cover_prepare_enter(&views[0], false));
	config.anim_enabled = true;
	views[1].txn.member = true;
	assert(!sweets_mode_cover_prepare_enter(&views[0], false));
	assert(views[1].scene_tree->node.enabled);
	cleanup(scene, views);
}

static void test_survivor_removal_restores_members(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	assert(sweets_mode_cover_prepare_enter(&views[0], false));
	assert(!views[1].scene_tree->node.enabled);
	sweets_mode_cover_forget_view(&views[0]);
	assert(workspace.mode_cover == NULL);
	assert(views[1].scene_tree->node.enabled);
	cleanup(scene, views);
}

int main(void) {
	test_maximize_captures_only_visible_tiled_members();
	test_fullscreen_captures_tiled_and_floating_layers();
	test_border_only_fullscreen_reuses_source_frame();
	test_fullscreen_to_maximize_keeps_tiled_members_hidden();
	test_maximize_to_fullscreen_freezes_floating_layer();
	test_unmaximize_captures_final_tiled_frame();
	test_unfullscreen_restores_both_destination_layers();
	test_rapid_reverse_hands_off_at_current_visual_box();
	test_capture_failure_keeps_geometry_fallback();
	test_disabled_and_busy_paths_are_immediate();
	test_survivor_removal_restores_members();
	return 0;
}
