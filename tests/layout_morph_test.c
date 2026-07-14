#include <assert.h>
#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "anim/layout_cover.h"
#include "anim/layout_morph.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static bool workspace_visible;
static bool target_monocle;
static struct sweets_view *target_winner;

int sweets_border_width(struct sweets_view *view) {
	(void)view;
	return 2;
}

struct wlr_scene_tree *sweets_scene_snapshot(
	struct wlr_scene_node *node, struct wlr_scene_tree *parent) {
	(void)node;
	(void)parent;
	return NULL;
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
	return target_monocle && view != target_winner;
}

void sweets_master_position_axes(enum sweets_master_position pos,
	bool *horizontal_split, bool *master_low) {
	*horizontal_split =
		pos == SWEETS_MASTER_LEFT || pos == SWEETS_MASTER_RIGHT;
	*master_low = pos == SWEETS_MASTER_LEFT || pos == SWEETS_MASTER_TOP;
}

static void append_view(struct sweets_workspace *workspace,
	struct sweets_view *view, struct wlr_scene *scene, int x, int y, int w,
	int h) {
	*view = (struct sweets_view){
		.workspace = workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = w,
		.tile_h = h,
		.revealed = true,
	};
	assert(view->scene_tree != NULL);
	wlr_scene_node_set_position(&view->scene_tree->node, x, y);
	wl_list_insert(workspace->views.prev, &view->link);
}

static void remove_views(struct wlr_scene *scene, struct sweets_view *master,
	struct sweets_view *winner, struct sweets_view *sibling) {
	sweets_layout_cover_finish(master->workspace);
	target_winner = NULL;
	target_monocle = false;
	wl_list_remove(&master->link);
	wl_list_remove(&winner->link);
	wl_list_remove(&sibling->link);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_horizontal_partition_fill_tracks_winner(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 250,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_output output = {.compositor = &compositor};
	struct sweets_workspace workspace = {
		.output = &output,
		.layout = SWEETS_LAYOUT_MONOCLE,
		.master_position = SWEETS_MASTER_LEFT,
	};
	wl_list_init(&workspace.views);
	workspace_visible = true;

	struct sweets_view master, winner, sibling;
	append_view(&workspace, &master, scene, 0, 0, 500, 1000);
	append_view(&workspace, &winner, scene, 508, 300, 492, 300);
	append_view(&workspace, &sibling, scene, 508, 0, 492, 292);
	target_winner = &winner;
	target_monocle = true;
	sweets_layout_morph_prepare(
		&workspace, SWEETS_LAYOUT_TILE, SWEETS_LAYOUT_MONOCLE);
	assert(!master.move_anim_partition_fill);
	assert(!winner.move_anim_partition_fill);
	assert(sibling.move_anim_partition_fill);
	assert(sibling.move_anim_partition_horizontal);

	winner.move_anim_active = true;
	winner.move_cur_x = 300;
	winner.move_cur_w = 700;
	sibling.move_from_x = 508;
	sibling.move_from_y = 0;
	sibling.move_from_w = 492;
	sibling.move_from_h = 292;
	struct wlr_box fill;
	assert(sweets_layout_morph_fill_box(&sibling, &fill));
	assert(fill.x == 300 && fill.y == 0);
	assert(fill.width == 700 && fill.height == 292);

	sibling.move_anim_active = true;
	sweets_layout_morph_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, SWEETS_LAYOUT_TILE);
	assert(sibling.move_anim_partition_fill);
	sibling.move_anim_active = false;
	target_monocle = false;
	wlr_scene_node_set_enabled(&master.scene_tree->node, false);
	wlr_scene_node_set_enabled(&sibling.scene_tree->node, false);
	master.pending_x = 0;
	master.pending_y = 0;
	master.pending_w = 500;
	master.pending_h = 1000;
	winner.pending_x = 508;
	winner.pending_y = 300;
	winner.pending_w = 492;
	winner.pending_h = 300;
	sibling.pending_x = 508;
	sibling.pending_y = 0;
	sibling.pending_w = 492;
	sibling.pending_h = 292;
	sweets_layout_morph_prepare_staged(&workspace);
	assert(!master.move_anim_partition_fill);
	assert(master.move_anim_partition_underlay);
	assert(master.move_anim_partition_horizontal);
	assert(!winner.move_anim_partition_fill);
	assert(sibling.move_anim_partition_fill);
	assert(sibling.move_anim_partition_horizontal);
	assert(sibling.move_anim_partition_reverse);

	winner.move_anim_active = true;
	winner.move_cur_x = 300;
	winner.move_cur_w = 700;
	winner.move_to_x = 508;
	winner.move_to_w = 492;
	master.move_to_x = 0;
	master.move_to_y = 0;
	master.move_to_w = 500;
	master.move_to_h = 1000;
	sibling.move_to_x = 508;
	sibling.move_to_y = 0;
	sibling.move_to_w = 492;
	sibling.move_to_h = 292;
	assert(sweets_layout_morph_fill_box(&sibling, &fill));
	assert(fill.x == 300 && fill.y == 0);
	assert(fill.width == 700 && fill.height == 292);
	assert(sweets_layout_morph_fill_box(&master, &fill));
	assert(fill.x == 0 && fill.y == 0);
	assert(fill.width == 292 && fill.height == 1000);
	remove_views(scene, &master, &winner, &sibling);
}

static void test_vertical_partition_fill_tracks_winner(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 250,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_output output = {.compositor = &compositor};
	struct sweets_workspace workspace = {
		.output = &output,
		.layout = SWEETS_LAYOUT_MONOCLE,
		.master_position = SWEETS_MASTER_TOP,
	};
	wl_list_init(&workspace.views);
	workspace_visible = true;

	struct sweets_view master, winner, sibling;
	append_view(&workspace, &master, scene, 0, 0, 1000, 500);
	append_view(&workspace, &winner, scene, 300, 508, 300, 492);
	append_view(&workspace, &sibling, scene, 0, 508, 292, 492);
	target_winner = &winner;
	target_monocle = true;
	sweets_layout_morph_prepare(
		&workspace, SWEETS_LAYOUT_TILE, SWEETS_LAYOUT_MONOCLE);
	assert(!master.move_anim_partition_fill);
	assert(sibling.move_anim_partition_fill);
	assert(!sibling.move_anim_partition_horizontal);

	winner.move_anim_active = true;
	winner.move_cur_y = 300;
	winner.move_cur_h = 700;
	sibling.move_from_x = 0;
	sibling.move_from_y = 508;
	sibling.move_from_w = 292;
	sibling.move_from_h = 492;
	struct wlr_box fill;
	assert(sweets_layout_morph_fill_box(&sibling, &fill));
	assert(fill.x == 0 && fill.y == 300);
	assert(fill.width == 292 && fill.height == 700);

	sweets_layout_morph_prepare(
		&workspace, SWEETS_LAYOUT_MONOCLE, SWEETS_LAYOUT_TILE);
	target_monocle = false;
	wlr_scene_node_set_enabled(&master.scene_tree->node, false);
	wlr_scene_node_set_enabled(&sibling.scene_tree->node, false);
	master.pending_x = 0;
	master.pending_y = 0;
	master.pending_w = 1000;
	master.pending_h = 500;
	winner.pending_x = 300;
	winner.pending_y = 508;
	winner.pending_w = 300;
	winner.pending_h = 492;
	sibling.pending_x = 0;
	sibling.pending_y = 508;
	sibling.pending_w = 292;
	sibling.pending_h = 492;
	sweets_layout_morph_prepare_staged(&workspace);
	assert(!master.move_anim_partition_fill);
	assert(master.move_anim_partition_underlay);
	assert(!master.move_anim_partition_horizontal);
	assert(sibling.move_anim_partition_fill);
	assert(!sibling.move_anim_partition_horizontal);
	assert(sibling.move_anim_partition_reverse);

	winner.move_cur_y = 300;
	winner.move_cur_h = 700;
	winner.move_to_y = 508;
	winner.move_to_h = 492;
	master.move_to_x = 0;
	master.move_to_y = 0;
	master.move_to_w = 1000;
	master.move_to_h = 500;
	sibling.move_to_x = 0;
	sibling.move_to_y = 508;
	sibling.move_to_w = 292;
	sibling.move_to_h = 492;
	assert(sweets_layout_morph_fill_box(&sibling, &fill));
	assert(fill.x == 0 && fill.y == 300);
	assert(fill.width == 292 && fill.height == 700);
	assert(sweets_layout_morph_fill_box(&master, &fill));
	assert(fill.x == 0 && fill.y == 0);
	assert(fill.width == 1000 && fill.height == 292);
	remove_views(scene, &master, &winner, &sibling);
}

static void test_high_side_underlay_tracks_winner(void) {
	struct sweets_workspace workspace;
	struct sweets_view winner = {
		.workspace = &workspace,
		.move_anim_active = true,
	};
	struct sweets_view underlay = {
		.workspace = &workspace,
		.move_anim_partition_underlay = true,
		.move_anim_partition_horizontal = true,
	};
	wl_list_init(&workspace.views);
	wl_list_insert(&workspace.views, &winner.link);
	wl_list_insert(workspace.views.prev, &underlay.link);

	winner.move_cur_x = 0;
	winner.move_cur_w = 700;
	winner.move_to_x = 0;
	winner.move_to_w = 500;
	underlay.move_to_x = 508;
	underlay.move_to_y = 0;
	underlay.move_to_w = 492;
	underlay.move_to_h = 1000;
	struct wlr_box box;
	assert(sweets_layout_morph_fill_box(&underlay, &box));
	assert(box.x == 708 && box.y == 0);
	assert(box.width == 292 && box.height == 1000);

	underlay.move_anim_partition_horizontal = false;
	winner.move_cur_y = 0;
	winner.move_cur_h = 700;
	winner.move_to_y = 0;
	winner.move_to_h = 500;
	underlay.move_to_x = 0;
	underlay.move_to_y = 508;
	underlay.move_to_w = 1000;
	underlay.move_to_h = 492;
	assert(sweets_layout_morph_fill_box(&underlay, &box));
	assert(box.x == 0 && box.y == 708);
	assert(box.width == 1000 && box.height == 292);

	wl_list_remove(&underlay.link);
	wl_list_remove(&winner.link);
}

int main(void) {
	test_horizontal_partition_fill_tracks_winner();
	test_vertical_partition_fill_tracks_winner();
	test_high_side_underlay_tracks_winner();
	return 0;
}
