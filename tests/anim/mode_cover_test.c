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
static bool snapshot_included_survivor;
static bool snapshot_included_hidden;
static bool snapshot_included_member;
static int clip_updates;
static struct sweets_view *survivor;
static struct sweets_view *hidden;
static struct sweets_view *member;

int sweets_border_width(struct sweets_view *view) {
	(void)view;
	return 2;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	if (snapshot_fails) {
		return NULL;
	}
	if (node == &parent->node) {
		snapshot_included_survivor = survivor->scene_tree->node.enabled;
		snapshot_included_hidden = hidden->scene_tree->node.enabled;
		snapshot_included_member = member->scene_tree->node.enabled;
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

void sweets_trace_reveal(const char *fmt, ...) {
	(void)fmt;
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
	workspace->normal_tree = &(*scene)->tree;

	for (size_t i = 0; i < 4; i++) {
		views[i] = (struct sweets_view){
			.compositor = compositor,
			.workspace = workspace,
			.scene_tree = wlr_scene_tree_create(&(*scene)->tree),
			.mode = SWEETS_VIEW_NORMAL,
			.tile_w = 500,
			.tile_h = 380,
			.revealed = true,
		};
		assert(views[i].scene_tree != NULL);
		wlr_scene_node_set_position(&views[i].scene_tree->node,
			(int)(i % 2) * 600, (int)(i / 2) * 400);
		wl_list_insert(workspace->views.prev, &views[i].link);
	}
	survivor = &views[0];
	member = &views[1];
	hidden = &views[2];
	wlr_scene_node_set_enabled(&hidden->scene_tree->node, false);
	views[3].floating = true;

	workspace_visible = true;
	snapshot_fails = false;
	snapshot_included_survivor = false;
	snapshot_included_hidden = false;
	snapshot_included_member = false;
	clip_updates = 0;
}

static void cleanup(struct wlr_scene *scene, struct sweets_view views[4]) {
	sweets_mode_cover_finish(views[0].workspace, false);
	for (size_t i = 0; i < 4; i++) {
		wl_list_remove(&views[i].link);
	}
	wlr_scene_node_destroy(&scene->tree.node);
	survivor = NULL;
	member = NULL;
	hidden = NULL;
}

static void test_maximize_freezes_only_visible_tiled_members(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);

	assert(sweets_mode_cover_prepare_maximize(&views[0]));
	assert(workspace.mode_cover != NULL);
	assert(!snapshot_included_survivor);
	assert(!snapshot_included_hidden);
	assert(snapshot_included_member);
	assert(!views[1].scene_tree->node.enabled);
	assert(!views[2].scene_tree->node.enabled);
	assert(views[3].scene_tree->node.enabled);
	assert(sweets_mode_cover_owns_view(&views[1]));
	assert(!sweets_mode_cover_owns_view(&views[2]));
	assert(!sweets_mode_cover_owns_view(&views[3]));
	struct wlr_box start;
	assert(sweets_mode_cover_start_box(&views[0], &start));
	assert(start.x == views[0].scene_tree->node.x);
	assert(start.y == views[0].scene_tree->node.y);
	assert(start.width == 500);
	assert(start.height == 380);

	views[0].mode = SWEETS_VIEW_MAXIMIZED;
	views[0].move_anim_active = true;
	sweets_mode_cover_update(&views[0]);
	assert(clip_updates >= 8);
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover != NULL);

	views[0].move_anim_active = false;
	sweets_mode_cover_maybe_finish(&workspace);
	assert(workspace.mode_cover == NULL);
	assert(!views[1].scene_tree->node.enabled);
	assert(!views[1].mode_cover_member);
	cleanup(scene, views);
}

static void test_capture_failure_restores_members(void) {
	struct sweets_config config;
	struct sweets_compositor compositor;
	struct sweets_output output;
	struct sweets_workspace workspace;
	struct wlr_scene *scene;
	struct sweets_view views[4];
	setup(&config, &compositor, &output, &workspace, &scene, views);
	snapshot_fails = true;

	assert(!sweets_mode_cover_prepare_maximize(&views[0]));
	assert(workspace.mode_cover == NULL);
	assert(views[1].scene_tree->node.enabled);
	assert(!views[1].mode_cover_member);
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
	assert(!sweets_mode_cover_prepare_maximize(&views[0]));
	assert(views[1].scene_tree->node.enabled);
	config.anim_enabled = true;
	views[1].txn_member = true;
	assert(!sweets_mode_cover_prepare_maximize(&views[0]));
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

	assert(sweets_mode_cover_prepare_maximize(&views[0]));
	assert(!views[1].scene_tree->node.enabled);
	sweets_mode_cover_forget_view(&views[0]);
	assert(workspace.mode_cover == NULL);
	assert(views[1].scene_tree->node.enabled);
	cleanup(scene, views);
}

int main(void) {
	test_maximize_freezes_only_visible_tiled_members();
	test_capture_failure_restores_members();
	test_disabled_and_busy_paths_are_immediate();
	test_survivor_removal_restores_members();
	return 0;
}
