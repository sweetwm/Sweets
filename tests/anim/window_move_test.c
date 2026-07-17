#include <assert.h>
#include <stdarg.h>
#include <stdbool.h>
#include <wlr/types/wlr_scene.h>

#include "anim/bezier.h"
#include "anim/view/move.h"
#include "anim/view/move_mask.h"
#include "compositor/compositor.h"
#include "diagnostics/trace.h"
#include "layout/visibility/occlusion.h"
#include "output/output.h"
#include "scene/border.h"
#include "shell/view/close.h"
#include "shell/view/saved_buffer.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static int border_w;
static int border_h;
static bool workspace_visible;
static bool has_saved_buffer;
static bool morph_box_available;
static bool morph_saw_committed_target;
static bool use_mode_clock;
static bool reuse_mode_source;
static int scaled_buffer_w;
static int scaled_buffer_h;
static struct wlr_box morph_box;
static struct timespec inherited_move_start;
static struct sweets_workspace *active_workspace;

double sweets_bezier_eval(const struct sweets_bezier *curve, double x) {
	(void)curve;
	return x;
}

int sweets_border_width(struct sweets_view *view) {
	(void)view;
	return 3;
}

void sweets_border_set_content(
	struct sweets_view *view, int content_w, int content_h) {
	(void)view;
	border_w = content_w;
	border_h = content_h;
}

struct wlr_box sweets_view_geometry(struct sweets_view *view) {
	(void)view;
	return (struct wlr_box){0};
}

bool sweets_view_has_saved_buffer(struct sweets_view *view) {
	(void)view;
	return has_saved_buffer;
}

void sweets_view_clip_saved_buffer(
	struct sweets_view *view, int width, int height) {
	(void)view;
	(void)width;
	(void)height;
}

void sweets_view_scale_saved_buffer(
	struct sweets_view *view, int width, int height) {
	(void)view;
	scaled_buffer_w = width;
	scaled_buffer_h = height;
}

void sweets_view_remove_saved_buffer(struct sweets_view *view) {
	(void)view;
	has_saved_buffer = false;
}

bool sweets_view_save_hidden_buffer(struct sweets_view *view) {
	(void)view;
	has_saved_buffer = true;
	return true;
}

bool sweets_layout_cover_take_hidden_sync(struct sweets_workspace *workspace) {
	(void)workspace;
	return false;
}

void sweets_layout_cover_capture_staged(struct sweets_workspace *workspace) {
	(void)workspace;
}

void sweets_layout_cover_update(
	struct sweets_workspace *workspace, struct sweets_view *winner) {
	(void)workspace;
	(void)winner;
}

void sweets_layout_cover_finish(struct sweets_workspace *workspace) {
	(void)workspace;
}

void sweets_layout_cover_maybe_finish(struct sweets_workspace *workspace) {
	(void)workspace;
}

void sweets_mode_cover_update(struct sweets_view *view) {
	(void)view;
}

bool sweets_mode_cover_move_started_at(
	const struct sweets_view *view, struct timespec *started_at) {
	(void)view;
	if (!use_mode_clock) {
		return false;
	}
	*started_at = inherited_move_start;
	return true;
}

bool sweets_mode_cover_can_reuse_source(
	struct sweets_view *view, int target_width, int target_height) {
	(void)view;
	(void)target_width;
	(void)target_height;
	return reuse_mode_source;
}

void sweets_mode_cover_maybe_finish(struct sweets_workspace *workspace) {
	(void)workspace;
}

void sweets_layout_arrange(struct sweets_compositor *compositor) {
	(void)compositor;
}

void sweets_layout_apply_occlusion(struct sweets_workspace *workspace) {
	(void)workspace;
}

void sweets_anim_move_apply_target_mask(struct sweets_view *view) {
	(void)view;
}

void sweets_close_snapshots_maybe_finish(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	(void)compositor;
	(void)workspace;
}

struct sweets_workspace *sweets_output_active_workspace(
	struct sweets_output *output) {
	(void)output;
	return active_workspace;
}

bool sweets_workspace_is_visible(const struct sweets_workspace *workspace) {
	(void)workspace;
	return workspace_visible;
}

void sweets_trace_reveal(const char *fmt, ...) {
	(void)fmt;
}

void sweets_layout_morph_forget_view(struct sweets_view *view) {
	view->move_anim.partition_fill = false;
	view->move_anim.partition_horizontal = false;
	view->move_anim.partition_reverse = false;
	view->move_anim.partition_underlay = false;
	view->move_anim.stationary_underlay = false;
}

bool sweets_layout_morph_fill_box(
	struct sweets_view *view, struct wlr_box *box) {
	if (!morph_box_available || !view->move_anim.partition_underlay) {
		return false;
	}
	morph_saw_committed_target =
		view->move_anim.to_x == view->scene_tree->node.x &&
		view->move_anim.to_y == view->scene_tree->node.y &&
		view->move_anim.to_w == view->tile_w &&
		view->move_anim.to_h == view->tile_h;
	*box = morph_box;
	return true;
}

static void test_commit_restores_transient_box(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.move_anim.active = true,
		.move_anim.cur_x = 1930,
		.move_anim.cur_y = 8,
		.move_anim.cur_w = 622,
		.move_anim.cur_h = 698,
	};
	assert(view.scene_tree != NULL);

	// A client commit restores the logical full-output target too early
	wlr_scene_node_set_position(&view.scene_tree->node, 1288, 8);
	border_w = 1258;
	border_h = 698;

	sweets_anim_move_reapply(&view);
	assert(view.scene_tree->node.x == 1930);
	assert(view.scene_tree->node.y == 8);
	assert(border_w == 622);
	assert(border_h == 698);

	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_inactive_move_keeps_logical_box(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_view view = {
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.move_anim.cur_x = 1930,
		.move_anim.cur_y = 8,
		.move_anim.cur_w = 622,
		.move_anim.cur_h = 698,
	};
	assert(view.scene_tree != NULL);
	wlr_scene_node_set_position(&view.scene_tree->node, 1288, 8);
	border_w = 1258;
	border_h = 698;

	sweets_anim_move_reapply(&view);
	assert(view.scene_tree->node.x == 1288);
	assert(border_w == 1258);
	assert(border_h == 698);

	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_occluded_view_does_not_animate(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 250,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 320,
		.tile_h = 180,
	};
	assert(view.scene_tree != NULL);
	wlr_scene_node_set_position(&view.scene_tree->node, 200, 100);
	wlr_scene_node_set_enabled(&view.scene_tree->node, false);
	workspace_visible = true;

	sweets_anim_move_begin(&view, 20, 10, 640, 720);

	assert(!view.move_anim.active);
	assert(view.scene_tree->node.x == 200);
	assert(view.scene_tree->node.y == 100);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_mode_transition_counts_configure_wait(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 1000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	wl_list_init(&workspace.views);
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 200,
		.tile_h = 150,
		.revealed = true,
	};
	assert(view.scene_tree != NULL);
	wl_list_insert(&workspace.views, &view.link);
	wlr_scene_node_set_position(&view.scene_tree->node, 100, 50);
	workspace_visible = true;
	use_mode_clock = true;
	clock_gettime(CLOCK_MONOTONIC, &inherited_move_start);
	inherited_move_start.tv_nsec -= 500000000L;
	if (inherited_move_start.tv_nsec < 0) {
		inherited_move_start.tv_sec--;
		inherited_move_start.tv_nsec += 1000000000L;
	}

	sweets_anim_move_begin(&view, 0, 0, 100, 100);

	assert(view.move_anim.active);
	assert(view.move_anim.cur_x == 0 && view.move_anim.cur_y == 0);
	assert(view.move_anim.cur_w == 100 && view.move_anim.cur_h == 100);
	assert(view.move_anim.duration_ms >= 490.0);
	assert(view.move_anim.duration_ms <= 510.0);
	sweets_anim_move_forget(&view);
	use_mode_clock = false;
	wl_list_remove(&view.link);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_mode_border_growth_scales_saved_frame(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 100000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	wl_list_init(&workspace.views);
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 504,
		.tile_h = 384,
		.revealed = true,
	};
	assert(view.scene_tree != NULL);
	wl_list_insert(&workspace.views, &view.link);
	workspace_visible = true;
	has_saved_buffer = true;
	reuse_mode_source = true;
	scaled_buffer_w = 0;
	scaled_buffer_h = 0;

	sweets_anim_move_begin(&view, 0, 0, 500, 380);

	assert(view.move_anim.active);
	assert(view.move_anim.uses_saved_buffer);
	assert(view.move_anim.scales_saved_buffer);
	assert(scaled_buffer_w == 500 && scaled_buffer_h == 380);
	sweets_anim_move_forget(&view);
	has_saved_buffer = false;
	reuse_mode_source = false;
	wl_list_remove(&view.link);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_mode_restore_crops_saved_frame(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 100000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	wl_list_init(&workspace.views);
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 500,
		.tile_h = 380,
		.revealed = true,
	};
	assert(view.scene_tree != NULL);
	wl_list_insert(&workspace.views, &view.link);
	workspace_visible = true;
	has_saved_buffer = true;
	reuse_mode_source = true;
	scaled_buffer_w = 0;
	scaled_buffer_h = 0;

	sweets_anim_move_begin(&view, 0, 0, 1000, 760);

	assert(view.move_anim.active);
	assert(view.move_anim.uses_saved_buffer);
	assert(!view.move_anim.scales_saved_buffer);
	assert(scaled_buffer_w == 0 && scaled_buffer_h == 0);
	sweets_anim_move_forget(&view);
	has_saved_buffer = false;
	reuse_mode_source = false;
	wl_list_remove(&view.link);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_target_occluded_view_holds_source_box(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 100000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_output output = {.compositor = &compositor};
	struct sweets_workspace workspace = {.output = NULL};
	wl_list_init(&workspace.views);
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 900,
		.tile_h = 700,
		.revealed = true,
		.move_anim.target_occluded = true,
	};
	assert(view.scene_tree != NULL);
	wl_list_insert(&workspace.views, &view.link);
	wlr_scene_node_set_position(&view.scene_tree->node, 300, 10);
	workspace_visible = true;
	active_workspace = &workspace;

	sweets_anim_move_begin(&view, 100, 10, 200, 700);
	assert(view.move_anim.active);
	assert(sweets_anim_move_tick(&output));
	assert(view.scene_tree->node.x == 100);
	assert(view.scene_tree->node.y == 10);
	assert(border_w == 200);
	assert(border_h == 700);

	active_workspace = NULL;
	wl_list_remove(&view.link);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_reversed_hold_settles_new_target(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 100000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	wl_list_init(&workspace.views);
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.revealed = true,
		.move_anim.active = true,
		.move_anim.target_occluded = true,
		.move_anim.cur_x = 100,
		.move_anim.cur_y = 10,
		.move_anim.cur_w = 200,
		.move_anim.cur_h = 700,
		.move_anim.from_x = 100,
		.move_anim.from_y = 10,
		.move_anim.from_w = 200,
		.move_anim.from_h = 700,
		// Stale shared-slot destination from the superseded round
		.move_anim.to_x = 644,
		.move_anim.to_y = 8,
		.move_anim.to_w = 900,
		.move_anim.to_h = 700,
		// New committed slot equals the frozen source box
		.tile_w = 200,
		.tile_h = 700,
	};
	assert(view.scene_tree != NULL);
	wl_list_insert(&workspace.views, &view.link);
	wlr_scene_node_set_position(&view.scene_tree->node, 100, 10);
	workspace_visible = true;
	active_workspace = &workspace;

	sweets_anim_move_begin(&view, 100, 10, 200, 700);

	assert(!view.move_anim.active);
	assert(!view.move_anim.target_occluded);
	assert(view.scene_tree->node.x == 100);
	assert(view.scene_tree->node.y == 10);
	assert(border_w == 200);
	assert(border_h == 700);

	active_workspace = NULL;
	wl_list_remove(&view.link);
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_hidden_reverse_partition_uses_snapshot(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 100000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 492,
		.tile_h = 292,
		.revealed = true,
		.move_anim.partition_fill = true,
		.move_anim.partition_horizontal = true,
		.move_anim.partition_reverse = true,
	};
	assert(view.scene_tree != NULL);
	wlr_scene_node_set_position(&view.scene_tree->node, 508, 0);
	wlr_scene_node_set_enabled(&view.scene_tree->node, false);
	workspace_visible = true;
	has_saved_buffer = true;

	sweets_anim_move_begin(&view, 0, 0, 1000, 1000);

	assert(view.move_anim.active);
	assert(view.move_anim.uses_saved_buffer);
	assert(view.scene_tree->node.enabled);
	assert(view.move_anim.from_w == 1000 && view.move_anim.from_h == 1000);
	assert(view.move_anim.to_w == 492 && view.move_anim.to_h == 292);
	sweets_anim_move_forget(&view);
	has_saved_buffer = false;
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_underlay_begins_from_moving_contact_edge(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_config config = {
		.anim_enabled = true,
		.anim_window_move_enabled = true,
		.anim_window_move_ms = 100000,
	};
	struct sweets_compositor compositor = {.config = &config};
	struct sweets_workspace workspace = {.output = NULL};
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 500,
		.tile_h = 1000,
		.revealed = true,
		.move_anim.partition_underlay = true,
	};
	assert(view.scene_tree != NULL);
	wlr_scene_node_set_position(&view.scene_tree->node, 0, 0);
	wlr_scene_node_set_enabled(&view.scene_tree->node, false);
	workspace_visible = true;
	morph_box = (struct wlr_box){0, 0, 292, 1000};
	morph_box_available = true;
	morph_saw_committed_target = false;

	sweets_anim_move_begin_layout_underlay(&view);

	assert(morph_saw_committed_target);
	assert(view.move_anim.active);
	assert(view.scene_tree->node.enabled);
	assert(view.move_anim.from_x == 0 && view.move_anim.from_y == 0);
	assert(view.move_anim.from_w == 292 && view.move_anim.from_h == 1000);
	assert(view.move_anim.to_w == 500 && view.move_anim.to_h == 1000);
	assert(border_w == 292 && border_h == 1000);
	sweets_anim_move_forget(&view);
	morph_box_available = false;
	wlr_scene_node_destroy(&scene->tree.node);
}

static void test_stationary_underlay_keeps_final_snapshot(void) {
	struct wlr_scene *scene = wlr_scene_create();
	assert(scene != NULL);
	struct sweets_compositor compositor = {0};
	struct sweets_workspace workspace = {0};
	struct sweets_view view = {
		.compositor = &compositor,
		.workspace = &workspace,
		.scene_tree = wlr_scene_tree_create(&scene->tree),
		.tile_w = 400,
		.tile_h = 300,
		.move_anim.partition_underlay = true,
		.move_anim.stationary_underlay = true,
	};
	assert(view.scene_tree != NULL);
	wlr_scene_node_set_enabled(&view.scene_tree->node, false);
	has_saved_buffer = true;

	sweets_anim_move_begin_layout_underlay(&view);

	assert(view.scene_tree->node.enabled);
	assert(!view.move_anim.active);
	assert(has_saved_buffer);
	assert(border_w == 400 && border_h == 300);
	sweets_anim_move_finish_late_reveal(&view);
	assert(has_saved_buffer);
	view.move_anim.stationary_underlay = false;
	sweets_anim_move_finish_late_reveal(&view);
	assert(!has_saved_buffer);
	wlr_scene_node_destroy(&scene->tree.node);
}

int main(void) {
	test_commit_restores_transient_box();
	test_inactive_move_keeps_logical_box();
	test_occluded_view_does_not_animate();
	test_mode_transition_counts_configure_wait();
	test_mode_border_growth_scales_saved_frame();
	test_mode_restore_crops_saved_frame();
	test_target_occluded_view_holds_source_box();
	test_reversed_hold_settles_new_target();
	test_hidden_reverse_partition_uses_snapshot();
	test_underlay_begins_from_moving_contact_edge();
	test_stationary_underlay_keeps_final_snapshot();
	return 0;
}
