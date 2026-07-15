#include <assert.h>
#include <stdbool.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "scene/border.h"
#include "session/lock.h"
#include "shell/view/close_focus.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct sweets_view *focused;
static struct sweets_view *mru;
static int focus_order;
static int warp_order;
static int clear_count;

bool sweets_session_lock_active(const struct sweets_compositor *compositor) {
	(void)compositor;
	return false;
}

struct sweets_view *sweets_view_focused(struct sweets_compositor *compositor) {
	(void)compositor;
	return focused;
}

struct sweets_view *sweets_view_workspace_mru(
	struct sweets_workspace *workspace, struct sweets_view *except) {
	(void)workspace;
	(void)except;
	return mru;
}

bool sweets_view_accepts_auto_focus(struct sweets_view *view) {
	(void)view;
	return true;
}

void sweets_view_focus(struct sweets_view *view) {
	focused = view;
	focus_order = 1;
}

void sweets_view_clear_keyboard_focus(struct sweets_compositor *compositor) {
	(void)compositor;
	focused = NULL;
	clear_count++;
}

void sweets_border_set_focused(struct sweets_view *view, bool is_focused) {
	(void)view;
	(void)is_focused;
}

void sweets_cursor_warp_to_view_visible_center(
	struct sweets_seat *seat, struct sweets_view *view) {
	(void)seat;
	assert(focused == view);
	warp_order = 2;
}

static void reset_state(void) {
	focused = NULL;
	mru = NULL;
	focus_order = 0;
	warp_order = 0;
	clear_count = 0;
}

static void test_pointer_follows_immediate_close_focus(void) {
	reset_state();
	struct sweets_config config = {.pointer_follow_focus = true};
	struct sweets_seat seat = {0};
	struct sweets_compositor compositor = {
		.config = &config,
		.seat = &seat,
	};
	struct sweets_view target = {.compositor = &compositor};
	struct sweets_close_focus_plan plan = {
		.active = true,
		.target = &target,
	};

	sweets_close_focus_apply(&compositor, plan);
	assert(focused == &target);
	assert(focus_order == 1);
	assert(warp_order == 2);
	assert(clear_count == 0);
}

static void test_disabled_pointer_follow_does_not_warp(void) {
	reset_state();
	struct sweets_config config = {.pointer_follow_focus = false};
	struct sweets_seat seat = {0};
	struct sweets_compositor compositor = {
		.config = &config,
		.seat = &seat,
	};
	struct sweets_view target = {.compositor = &compositor};
	struct sweets_close_focus_plan plan = {
		.active = true,
		.target = &target,
	};

	sweets_close_focus_apply(&compositor, plan);
	assert(focused == &target);
	assert(focus_order == 1);
	assert(warp_order == 0);
}

static void test_missing_target_clears_without_warp(void) {
	reset_state();
	struct sweets_config config = {.pointer_follow_focus = true};
	struct sweets_seat seat = {0};
	struct sweets_compositor compositor = {
		.config = &config,
		.seat = &seat,
	};
	struct sweets_close_focus_plan plan = {.active = true};

	sweets_close_focus_apply(&compositor, plan);
	assert(focused == NULL);
	assert(clear_count == 1);
	assert(warp_order == 0);
}

int main(void) {
	test_pointer_follows_immediate_close_focus();
	test_disabled_pointer_follow_does_not_warp();
	test_missing_target_clears_without_warp();
	return 0;
}
