#include <assert.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include <wlr/types/wlr_keyboard.h>
#include <xkbcommon/xkbcommon-keysyms.h>

#include "config/config.h"
#include "config/environment.h"
#include "config/monitor_transaction.h"

static struct sweets_config *load_source(const char *source) {
	char path[] = "/tmp/sweets-config-test-XXXXXX";
	int fd = mkstemp(path);
	assert(fd >= 0);
	FILE *file = fdopen(fd, "w");
	assert(file != NULL);
	assert(fputs(source, file) >= 0);
	assert(fclose(file) == 0);

	struct sweets_config *config = sweets_config_load(path);
	assert(unlink(path) == 0);
	return config;
}

static char *make_temp_dir(void) {
	char *path = strdup("/tmp/sweets-config-home-XXXXXX");
	assert(path != NULL);
	assert(mkdtemp(path) != NULL);
	return path;
}

static void write_user_config(const char *home, const char *source) {
	char dir[PATH_MAX];
	assert(snprintf(dir, sizeof(dir), "%s/sweets", home) <
		(int)sizeof(dir));
	assert(mkdir(dir, 0700) == 0);

	char path[PATH_MAX];
	assert(snprintf(path, sizeof(path), "%s/sweets.lua", dir) <
		(int)sizeof(path));
	FILE *file = fopen(path, "w");
	assert(file != NULL);
	assert(fputs(source, file) >= 0);
	assert(fclose(file) == 0);
}

static void remove_user_config_home(const char *home, bool has_config) {
	if (has_config) {
		char path[PATH_MAX];
		assert(snprintf(path, sizeof(path), "%s/sweets/sweets.lua",
			       home) < (int)sizeof(path));
		assert(unlink(path) == 0);
		assert(snprintf(path, sizeof(path), "%s/sweets", home) <
			(int)sizeof(path));
		assert(rmdir(path) == 0);
	}
	assert(rmdir(home) == 0);
}

static bool close_enough(float actual, float expected) {
	float difference = actual - expected;
	if (difference < 0.0f) {
		difference = -difference;
	}
	return difference < 0.001f;
}

static void test_separate_config_sections(void) {
	struct sweets_config *config = load_source(
		"sweets.general({ mod_key = 'ALT', "
		"workspace_mode = 'per_monitor', "
		"workspace_count = 5, "
		"workspace_move_follow = true, "
		"focus_cross_monitor = false, "
		"move_cross_monitor = false, "
		"drag_center_cursor = false, "
		"allow_tearing = true, "
		"explicit_sync = false })\n"
		"sweets.special({ dim = '#01020380' })\n"
		"sweets.animations({ enabled = false, workspace_switch = { "
		"enabled = true, duration = 320, direction = 'vertical', "
		"curve = '0.1,0.2,0.3,0.4' }, window_open = { "
		"enabled = false, type = 'zoom', initial_scale = 0.65, "
		"duration = 150, curve = '0.5,0.6,0.7,0.8' "
		"}, window_close = { "
		"enabled = false, duration = 175, curve = '0.2,0.4,0.6,0.9' "
		"} })\n"
		"sweets.layout({ master = 60, new_window = 'stack', "
		"reorder_ratio = 0.6, default = 'monocle' })\n"
		"sweets.gaps({ inner = 6, outer = 12, smart = true })\n"
		"sweets.border({ width = 4, smart = true, "
		"focused = '#11223344', "
		"unfocused = 'AABBCC', urgent = '#FF0000' })\n"
		"sweets.tabbar({ height = 30, gap = 12, content_gap = 5, "
		"urgent_bg = '#FF8800', urgent_fg = '#00FF00' "
		"})\n"
		"sweets.keyboard({ numlock = false, repeat_rate = 50, "
		"repeat_delay = 250, rules = 'evdev', model = 'pc105', "
		"layout = 'us', variant = '', options = 'caps:escape' })\n"
		"sweets.pointer({ follow_focus = false, "
		"follow_focus_restore = false, "
		"follow_workspace = true, follow_new_window = false, "
		"hide_when_following = true })\n"
		"sweets.input({ tap = true, tap_drag = false, "
		"tap_drag_lock = true, natural_scroll = true, "
		"left_handed = false, middle_emulation = true, "
		"disable_while_typing = true, accel_speed = 0.25, "
		"accel_profile = 'flat' })\n");
	assert(config != NULL);
	assert(config->mod_key == WLR_MODIFIER_ALT);
	assert(config->workspace_mode == SWEETS_WORKSPACE_PER_MONITOR);
	assert(config->workspace_limit == 5);
	assert(config->workspace_move_follow);
	assert(!config->focus_cross_monitor);
	assert(!config->move_cross_monitor);
	assert(!config->drag_center_cursor);
	assert(config->allow_tearing);
	assert(!config->explicit_sync);
	assert(close_enough(config->special_dim[0], 0x01 / 255.0f));
	assert(close_enough(config->special_dim[1], 0x02 / 255.0f));
	assert(close_enough(config->special_dim[2], 0x03 / 255.0f));
	assert(close_enough(config->special_dim[3], 0x80 / 255.0f));
	assert(config->gap_inner == 6);
	assert(config->gap_outer == 12);
	assert(config->smart_gaps);
	assert(config->master_percent == 60);
	assert(!config->anim_enabled);
	assert(config->anim_workspace_enabled);
	assert(config->anim_workspace_ms == 320);
	assert(config->anim_workspace_direction == SWEETS_ANIM_DIR_VERTICAL);
	assert(close_enough((float)config->anim_workspace_curve.x1, 0.1f));
	assert(close_enough((float)config->anim_workspace_curve.y1, 0.2f));
	assert(close_enough((float)config->anim_workspace_curve.x2, 0.3f));
	assert(close_enough((float)config->anim_workspace_curve.y2, 0.4f));
	assert(!config->anim_window_open_enabled);
	assert(config->anim_window_open_type == SWEETS_ANIM_WINDOW_OPEN_ZOOM);
	assert(close_enough(config->anim_window_open_initial_scale, 0.65f));
	assert(config->anim_window_open_ms == 150);
	assert(close_enough((float)config->anim_window_open_curve.x1, 0.5f));
	assert(close_enough((float)config->anim_window_open_curve.y2, 0.8f));
	assert(!config->anim_window_close_enabled);
	assert(config->anim_window_close_ms == 175);
	assert(close_enough((float)config->anim_window_close_curve.x1, 0.2f));
	assert(close_enough((float)config->anim_window_close_curve.y2, 0.9f));
	assert(close_enough(config->reorder_ratio, 0.6f));
	assert(config->new_window == SWEETS_NEW_WINDOW_STACK);
	assert(config->default_layout == SWEETS_LAYOUT_MONOCLE);
	assert(config->border_width == 4);
	assert(config->smart_borders);
	assert(close_enough(config->border_focused[0], 0x11 / 255.0f));
	assert(close_enough(config->border_focused[1], 0x22 / 255.0f));
	assert(close_enough(config->border_focused[2], 0x33 / 255.0f));
	assert(close_enough(config->border_focused[3], 0x44 / 255.0f));
	assert(close_enough(config->border_unfocused[0], 0xAA / 255.0f));
	assert(close_enough(config->border_unfocused[1], 0xBB / 255.0f));
	assert(close_enough(config->border_unfocused[2], 0xCC / 255.0f));
	assert(close_enough(config->border_unfocused[3], 1.0f));
	assert(close_enough(config->border_urgent[0], 1.0f));
	assert(close_enough(config->border_urgent[1], 0.0f));
	assert(close_enough(config->border_urgent[2], 0.0f));
	assert(close_enough(config->border_urgent[3], 1.0f));
	assert(config->tabbar_height == 30);
	assert(config->tabbar_gap == 12);
	assert(config->tabbar_content_gap == 5);
	assert(close_enough(config->tabbar_urgent_bg[0], 0xFF / 255.0f));
	assert(close_enough(config->tabbar_urgent_bg[1], 0x88 / 255.0f));
	assert(close_enough(config->tabbar_urgent_bg[2], 0.0f));
	assert(close_enough(config->tabbar_urgent_bg[3], 1.0f));
	assert(close_enough(config->tabbar_urgent_fg[0], 0.0f));
	assert(close_enough(config->tabbar_urgent_fg[1], 1.0f));
	assert(close_enough(config->tabbar_urgent_fg[2], 0.0f));
	assert(close_enough(config->tabbar_urgent_fg[3], 1.0f));
	assert(!config->keyboard_numlock);
	assert(config->keyboard_repeat_rate == 50);
	assert(config->keyboard_repeat_delay == 250);
	assert(strcmp(config->keyboard_rules, "evdev") == 0);
	assert(strcmp(config->keyboard_model, "pc105") == 0);
	assert(strcmp(config->keyboard_layout, "us") == 0);
	assert(strcmp(config->keyboard_variant, "") == 0);
	assert(strcmp(config->keyboard_options, "caps:escape") == 0);
	assert(!config->pointer_follow_focus);
	assert(!config->pointer_follow_focus_restore);
	assert(config->pointer_follow_workspace);
	assert(!config->pointer_follow_new_window);
	assert(config->pointer_hide_when_following);
	assert(config->input.tap.configured);
	assert(config->input.tap.value);
	assert(config->input.tap_drag.configured);
	assert(!config->input.tap_drag.value);
	assert(config->input.tap_drag_lock.configured);
	assert(config->input.tap_drag_lock.value);
	assert(config->input.natural_scroll.configured);
	assert(config->input.natural_scroll.value);
	assert(config->input.left_handed.configured);
	assert(!config->input.left_handed.value);
	assert(config->input.middle_emulation.configured);
	assert(config->input.middle_emulation.value);
	assert(config->input.disable_while_typing.configured);
	assert(config->input.disable_while_typing.value);
	assert(config->input.has_accel_speed);
	assert(close_enough((float)config->input.accel_speed, 0.25f));
	assert(config->input.accel_profile == SWEETS_INPUT_ACCEL_FLAT);
	sweets_config_destroy(config);
}

static void test_input_rules(void) {
	struct sweets_config *config = load_source(
		"sweets.input({ natural_scroll = false, accel_speed = 0.1 })\n"
		"sweets.input('pointer', { middle_emulation = true })\n"
		"sweets.input('touchpad', { tap = true, "
		"disable_while_typing = true })\n"
		"sweets.input('mouse', { natural_scroll = false, "
		"accel_profile = 'flat' })\n"
		"sweets.input('name:ELAN', { accel_speed = -0.25 })\n");
	assert(config != NULL);
	assert(config->input.natural_scroll.configured);
	assert(!config->input.natural_scroll.value);
	assert(config->input.has_accel_speed);
	assert(close_enough((float)config->input.accel_speed, 0.1f));
	assert(config->input_rule_count == 4);

	const struct sweets_input_rule *pointer = &config->input_rules[0];
	assert(pointer->match == SWEETS_INPUT_MATCH_POINTER);
	assert(pointer->name == NULL);
	assert(pointer->settings.middle_emulation.configured);
	assert(pointer->settings.middle_emulation.value);

	const struct sweets_input_rule *touchpad = &config->input_rules[1];
	assert(touchpad->match == SWEETS_INPUT_MATCH_TOUCHPAD);
	assert(touchpad->settings.tap.configured);
	assert(touchpad->settings.tap.value);
	assert(touchpad->settings.disable_while_typing.configured);
	assert(touchpad->settings.disable_while_typing.value);

	const struct sweets_input_rule *mouse = &config->input_rules[2];
	assert(mouse->match == SWEETS_INPUT_MATCH_MOUSE);
	assert(mouse->settings.natural_scroll.configured);
	assert(!mouse->settings.natural_scroll.value);
	assert(mouse->settings.accel_profile == SWEETS_INPUT_ACCEL_FLAT);

	const struct sweets_input_rule *name = &config->input_rules[3];
	assert(name->match == SWEETS_INPUT_MATCH_NAME);
	assert(strcmp(name->name, "ELAN") == 0);
	assert(name->settings.has_accel_speed);
	assert(close_enough((float)name->settings.accel_speed, -0.25f));
	sweets_config_destroy(config);
}

static void test_switch_bindings(void) {
	struct sweets_config *config = load_source(
		"sweets.bindswitch('lid:closed', 'veila')\n"
		"sweets.bindswitch('lid:open', 'sweetctl output all power "
		"on')\n"
		"sweets.bindswitch('tablet_mode:on', 'notify-send tablet')\n");
	assert(config != NULL);
	assert(config->switch_binding_count == 3);
	assert(config->switch_bindings[0].type == SWEETS_SWITCH_LID);
	assert(config->switch_bindings[0].enabled);
	assert(strcmp(config->switch_bindings[0].command, "veila") == 0);
	assert(config->switch_bindings[1].type == SWEETS_SWITCH_LID);
	assert(!config->switch_bindings[1].enabled);
	assert(config->switch_bindings[2].type == SWEETS_SWITCH_TABLET_MODE);
	assert(config->switch_bindings[2].enabled);
	sweets_config_destroy(config);
}

static void test_layout_cycle(void) {
	struct sweets_config *config = load_source(
		"sweets.layout({ default = 'dwindle', "
		"cycle = { 'tile', 'dwindle', 'grid' } })\n"
		"sweets.bind('MOD+w', 'cycle_layout')\n"
		"sweets.bind('MOD+Shift+w', 'cycle_layout', 'prev')\n");
	assert(config != NULL);
	assert(config->default_layout == SWEETS_LAYOUT_DWINDLE);
	assert(config->layout_cycle != NULL);
	assert(config->layout_cycle_len == 3);
	assert(config->layout_cycle[0] == SWEETS_LAYOUT_TILE);
	assert(config->layout_cycle[1] == SWEETS_LAYOUT_DWINDLE);
	assert(config->layout_cycle[2] == SWEETS_LAYOUT_GRID);

	// Default cycle_layout stores +1, the 'prev' variant stores -1
	bool saw_forward = false;
	bool saw_backward = false;
	for (size_t i = 0; i < config->binding_count; i++) {
		if (config->bindings[i].action != SWEETS_ACTION_LAYOUT_CYCLE) {
			continue;
		}
		if (config->bindings[i].arg == 1) {
			saw_forward = true;
		} else if (config->bindings[i].arg == -1) {
			saw_backward = true;
		}
	}
	assert(saw_forward && saw_backward);
	sweets_config_destroy(config);
}

static void test_monitor_config(void) {
	struct sweets_config *config = load_source("sweets.monitor('DP-4', {\n"
						   "  position = { 0, 10 },\n"
						   "  scale = 1.5,\n"
						   "  mode = { 3840, 2160 },\n"
						   "  refresh_hz = 59.94,\n"
						   "  transform = '90',\n"
						   "  enabled = false,\n"
						   "})\n");
	assert(config != NULL);
	assert(config->monitor_count == 1);
	const struct sweets_monitor_config *monitor =
		sweets_config_find_monitor(config, "DP-4");
	assert(monitor != NULL);
	assert(monitor->has_position);
	assert(monitor->x == 0);
	assert(monitor->y == 10);
	assert(monitor->has_scale);
	assert(close_enough(monitor->scale, 1.5f));
	assert(monitor->has_mode);
	assert(monitor->width == 3840);
	assert(monitor->height == 2160);
	assert(monitor->refresh_mhz == 59940);
	assert(monitor->has_transform);
	assert(monitor->transform == WL_OUTPUT_TRANSFORM_90);
	assert(monitor->has_enabled);
	assert(!monitor->enabled);
	assert(sweets_config_find_monitor(config, "DP-2") == NULL);
	sweets_config_destroy(config);
}

static void test_monitor_transaction(void) {
	struct sweets_config *config =
		load_source("sweets.monitor('DP-1', { scale = 1.25 })\n");
	assert(config != NULL);
	const struct sweets_monitor_config *original =
		sweets_config_find_monitor(config, "DP-1");
	assert(original != NULL);
	char *original_name = original->name;

	struct sweets_monitor_transaction transaction;
	assert(sweets_monitor_transaction_init(&transaction, config));
	struct sweets_config *staged =
		sweets_monitor_transaction_config(&transaction);
	struct sweets_monitor_config *monitor =
		sweets_config_monitor_mut(staged, "DP-1");
	assert(monitor != NULL);
	assert(monitor->name != original_name);
	assert(sweets_monitor_config_set_scale(monitor, 2.0));
	struct sweets_monitor_config *added =
		sweets_config_monitor_mut(staged, "DP-2");
	assert(added != NULL);
	assert(sweets_monitor_config_set_enabled(added, false));
	assert(close_enough(
		sweets_config_find_monitor(config, "DP-1")->scale, 1.25f));
	assert(sweets_config_find_monitor(config, "DP-2") == NULL);
	sweets_monitor_transaction_finish(&transaction);
	assert(close_enough(
		sweets_config_find_monitor(config, "DP-1")->scale, 1.25f));

	assert(sweets_monitor_transaction_init(&transaction, config));
	staged = sweets_monitor_transaction_config(&transaction);
	monitor = sweets_config_monitor_mut(staged, "DP-1");
	assert(monitor != NULL);
	assert(sweets_monitor_config_set_scale(monitor, 2.0));
	added = sweets_config_monitor_mut(staged, "DP-2");
	assert(added != NULL);
	assert(sweets_monitor_config_set_enabled(added, false));
	sweets_monitor_transaction_commit(&transaction);
	assert(close_enough(
		sweets_config_find_monitor(config, "DP-1")->scale, 2.0f));
	const struct sweets_monitor_config *committed =
		sweets_config_find_monitor(config, "DP-2");
	assert(committed != NULL);
	assert(committed->has_enabled);
	assert(!committed->enabled);
	sweets_monitor_transaction_finish(&transaction);
	sweets_config_destroy(config);
}

static void test_workspace_config(void) {
	struct sweets_config *config =
		load_source("sweets.workspace(1, { monitor = 'DP-4' })\n"
			    "sweets.workspace(2, { monitor = 'DP-2' })\n"
			    "sweets.workspace(2, { monitor = 'DP-1' })\n");
	assert(config != NULL);
	assert(config->workspace_count == 2);
	assert(strcmp(sweets_config_workspace_monitor(config, 0), "DP-4") == 0);
	assert(strcmp(sweets_config_workspace_monitor(config, 1), "DP-1") == 0);
	assert(sweets_config_workspace_monitor(config, 2) == NULL);
	sweets_config_destroy(config);
}

static void test_env_config(void) {
	struct sweets_config *config =
		load_source("sweets.env('GTK_IM_MODULE', 'ibus')\n"
			    "sweets.env('GTK_IM_MODULE', 'fcitx')\n"
			    "sweets.env('MOZ_ENABLE_WAYLAND', '1')\n");
	assert(config != NULL);
	assert(config->env_count == 2);
	const struct sweets_env *gtk =
		sweets_config_find_env(config, "GTK_IM_MODULE");
	assert(gtk != NULL);
	assert(strcmp(gtk->value, "fcitx") == 0);
	const struct sweets_env *moz =
		sweets_config_find_env(config, "MOZ_ENABLE_WAYLAND");
	assert(moz != NULL);
	assert(strcmp(moz->value, "1") == 0);
	assert(sweets_config_find_env(config, "GDK_BACKEND") == NULL);

	sweets_config_destroy(config);
}

static void test_env_transaction(void) {
	const char *keep = "SWEETS_TEST_ENV_KEEP";
	const char *remove = "SWEETS_TEST_ENV_REMOVE";
	const char *empty = "SWEETS_TEST_ENV_EMPTY";
	struct sweets_config *current = load_source(
		"sweets.env('SWEETS_TEST_ENV_KEEP', 'configured-before')\n"
		"sweets.env('SWEETS_TEST_ENV_REMOVE', 'configured-before')\n");
	struct sweets_config *next =
		load_source("sweets.env('SWEETS_TEST_ENV_KEEP', 'after')\n"
			    "sweets.env('SWEETS_TEST_ENV_EMPTY', '')\n");
	assert(current != NULL);
	assert(next != NULL);
	assert(setenv(keep, "process-before", 1) == 0);
	assert(setenv(remove, "remove-before", 1) == 0);
	assert(unsetenv(empty) == 0);

	struct sweets_env_transaction transaction = {0};
	assert(sweets_env_transaction_start(&transaction, current, next));
	assert(strcmp(getenv(keep), "after") == 0);
	assert(getenv(remove) == NULL);
	assert(getenv(empty) != NULL && strcmp(getenv(empty), "") == 0);
	assert(sweets_env_transaction_rollback(&transaction));
	assert(strcmp(getenv(keep), "process-before") == 0);
	assert(strcmp(getenv(remove), "remove-before") == 0);
	assert(getenv(empty) == NULL);
	sweets_env_transaction_finish(&transaction);

	assert(sweets_env_transaction_start(&transaction, current, next));
	sweets_env_transaction_commit(&transaction);
	sweets_env_transaction_finish(&transaction);
	assert(strcmp(getenv(keep), "after") == 0);
	assert(getenv(remove) == NULL);
	assert(getenv(empty) != NULL && strcmp(getenv(empty), "") == 0);

	assert(unsetenv(keep) == 0);
	assert(unsetenv(remove) == 0);
	assert(unsetenv(empty) == 0);
	sweets_config_destroy(next);
	sweets_config_destroy(current);
}

static void test_env_apply_failure_rolls_back(void) {
	const char *name = "SWEETS_TEST_ENV_ROLLBACK";
	struct sweets_config *config = load_source(
		"sweets.env('SWEETS_TEST_ENV_ROLLBACK', 'after')\n");
	assert(config != NULL);
	struct sweets_env invalid = {
		.name = strdup("SWEETS_TEST_INVALID=NAME"),
		.value = strdup("value"),
	};
	assert(invalid.name != NULL);
	assert(invalid.value != NULL);
	assert(sweets_config_add_env(config, invalid));
	assert(setenv(name, "before", 1) == 0);

	assert(!sweets_env_apply_initial(config));
	assert(strcmp(getenv(name), "before") == 0);

	assert(unsetenv(name) == 0);
	sweets_config_destroy(config);
}

static void test_exec_once_config(void) {
	struct sweets_config *config =
		load_source("sweets.exec_once('waybar')\n"
			    "sweets.exec_once('veila')\n"
			    "sweets.exec_once('awww-daemon')\n");
	assert(config != NULL);
	assert(config->startup_command_count == 3);
	assert(strcmp(config->startup_commands[0].command, "waybar") == 0);
	assert(strcmp(config->startup_commands[1].command, "veila") == 0);
	assert(strcmp(config->startup_commands[2].command, "awww-daemon") == 0);
	sweets_config_destroy(config);
}

static void test_view_rules(void) {
	struct sweets_config *config = load_source(
		"sweets.rule({ app_id = 'wezterm', workspace = 2 })\n"
		"sweets.rule({ title = 'Picture-in-Picture', floating = true, "
		"focus = false })\n"
		"sweets.rule({ backend = 'xwayland', app_id = 'steam', "
		"monitor = 'DP-1' })\n"
		"sweets.rule({ backend = 'xdg' })\n"
		"sweets.rule({ app_id = 'mpv', floating = false, "
		"workspace = 10 })\n"
		"sweets.rule({ app_id = 'nautilus', floating = true, "
		"size = { 900, 700 } })\n"
		"sweets.rule({ app_id = 'half', floating = true, "
		"size = { 0.5, 0.25 } })\n"
		"sweets.rule({ app_id = 'pip', floating = true, "
		"size = { 480, 270 }, position = 'top-right' })\n"
		"sweets.rule({ app_id = 'coords', floating = true, "
		"position = { 100, 0.25 } })\n"
		"sweets.rule({ app_id = 'gimp', maximized = true })\n"
		"sweets.rule({ app_id = 'mpv-full', fullscreen = true })\n");
	assert(config != NULL);
	assert(config->view_rule_count == 11);

	const struct sweets_view_rule *wez = &config->view_rules[0];
	assert(strcmp(wez->app_id, "wezterm") == 0);
	assert(wez->title == NULL);
	assert(wez->monitor == NULL);
	assert(wez->backend == SWEETS_RULE_ANY);
	assert(wez->has_workspace);
	assert(wez->workspace == 1); // 1-based 2 stored 0-based
	assert(!wez->has_floating);
	assert(!wez->has_focus);

	const struct sweets_view_rule *pip = &config->view_rules[1];
	assert(pip->app_id == NULL);
	assert(strcmp(pip->title, "Picture-in-Picture") == 0);
	assert(pip->has_floating);
	assert(pip->floating);
	assert(pip->has_focus);
	assert(!pip->focus);
	assert(!pip->has_workspace);

	const struct sweets_view_rule *steam = &config->view_rules[2];
	assert(steam->backend == SWEETS_RULE_XWAYLAND);
	assert(strcmp(steam->app_id, "steam") == 0);
	assert(strcmp(steam->monitor, "DP-1") == 0);
	assert(!steam->has_workspace);

	const struct sweets_view_rule *xdg = &config->view_rules[3];
	assert(xdg->backend == SWEETS_RULE_XDG);
	assert(xdg->app_id == NULL);
	assert(xdg->title == NULL);
	assert(xdg->monitor == NULL);

	const struct sweets_view_rule *mpv = &config->view_rules[4];
	assert(mpv->has_floating);
	assert(!mpv->floating);
	assert(mpv->has_workspace);
	assert(mpv->workspace == 9); // 1-based 10 stored 0-based
	assert(!mpv->has_size);

	const struct sweets_view_rule *nautilus = &config->view_rules[5];
	assert(nautilus->has_size);
	assert(close_enough((float)nautilus->width, 900.0f));
	assert(close_enough((float)nautilus->height, 700.0f));

	const struct sweets_view_rule *half = &config->view_rules[6];
	assert(half->has_size);
	assert(close_enough((float)half->width, 0.5f));
	assert(close_enough((float)half->height, 0.25f));
	assert(!half->has_anchor);

	const struct sweets_view_rule *corner = &config->view_rules[7];
	assert(corner->has_anchor);
	assert(corner->anchor == SWEETS_ANCHOR_TOP_RIGHT);
	assert(!corner->has_coords);

	const struct sweets_view_rule *coords = &config->view_rules[8];
	assert(coords->has_coords);
	assert(!coords->has_anchor);
	assert(close_enough((float)coords->coords_x, 100.0f));
	assert(close_enough((float)coords->coords_y, 0.25f));
	assert(!coords->has_maximized);

	const struct sweets_view_rule *gimp = &config->view_rules[9];
	assert(gimp->has_maximized);
	assert(gimp->maximized);
	assert(!gimp->has_fullscreen);

	const struct sweets_view_rule *full = &config->view_rules[10];
	assert(full->has_fullscreen);
	assert(full->fullscreen);
	assert(!full->has_maximized);
	sweets_config_destroy(config);
}

static void test_workspace_mode(void) {
	struct sweets_config *defaults = load_source("\n");
	assert(defaults != NULL);
	assert(defaults->workspace_mode == SWEETS_WORKSPACE_SHARED);
	assert(!defaults->workspace_move_follow);
	assert(defaults->focus_cross_monitor);
	assert(defaults->move_cross_monitor);
	assert(defaults->pointer_follow_focus_restore);
	assert(!defaults->allow_tearing);
	assert(defaults->explicit_sync);
	sweets_config_destroy(defaults);

	struct sweets_config *shared =
		load_source("sweets.general({ workspace_mode = 'shared' })\n");
	assert(shared != NULL);
	assert(shared->workspace_mode == SWEETS_WORKSPACE_SHARED);
	sweets_config_destroy(shared);

	assert(load_source(
		       "sweets.general({ workspace_mode = 'sometimes' })\n") ==
		NULL);
	assert(load_source("sweets.general({ workspace_mode = 4 })\n") == NULL);
}

// Look up the action bound to a key combo, or SWEETS_ACTION_NONE
static const struct sweets_keybinding *bound_binding(
	const struct sweets_config *config, uint32_t mods, xkb_keysym_t sym) {
	for (size_t i = 0; i < config->binding_count; i++) {
		const struct sweets_keybinding *binding = &config->bindings[i];
		if (binding->sequence_length == 1 &&
			binding->sequence[0].modifiers == mods &&
			binding->sequence[0].keysym == sym) {
			return binding;
		}
	}
	return NULL;
}

static enum sweets_action bound_action(
	const struct sweets_config *config, uint32_t mods, xkb_keysym_t sym) {
	const struct sweets_keybinding *binding =
		bound_binding(config, mods, sym);
	return binding != NULL ? binding->action : SWEETS_ACTION_NONE;
}

static void test_bindings_replace_existing_keys(void) {
	uint32_t mod = WLR_MODIFIER_LOGO;

	struct sweets_config *config =
		load_source("sweets.bind('MOD+Return', 'spawn', 'foot')\n"
			    "sweets.bind('MOD+Return', 'close')\n"
			    "sweets.bind('MOD+l', 'focus_right')\n"
			    "sweets.bind('MOD+l', 'spawn', 'alacritty')\n");
	assert(config != NULL);
	assert(bound_action(config, mod, XKB_KEY_Return) ==
		SWEETS_ACTION_CLOSE);

	const struct sweets_keybinding *binding =
		bound_binding(config, mod, XKB_KEY_l);
	assert(binding != NULL);
	assert(binding->action == SWEETS_ACTION_SPAWN);
	assert(strcmp(binding->spawn_command, "alacritty") == 0);
	sweets_config_destroy(config);
}

static void test_key_sequences(void) {
	struct sweets_config *config =
		load_source("sweets.bind('MOD+b f', 'spawn', 'firefox')\n"
			    "sweets.bind('MOD+b c', 'spawn', 'chromium')\n"
			    "sweets.bind('MOD+space t', 'spawn', 'foot')\n");
	assert(config != NULL);
	assert(config->binding_count == 3);

	const struct sweets_keybinding *firefox = &config->bindings[0];
	assert(firefox->sequence_length == 2);
	assert(firefox->sequence[0].modifiers == WLR_MODIFIER_LOGO);
	assert(firefox->sequence[0].keysym == XKB_KEY_b);
	assert(firefox->sequence[1].modifiers == 0);
	assert(firefox->sequence[1].keysym == XKB_KEY_f);
	assert(firefox->action == SWEETS_ACTION_SPAWN);
	assert(strcmp(firefox->spawn_command, "firefox") == 0);

	const struct sweets_keybinding *chromium = &config->bindings[1];
	assert(chromium->sequence_length == 2);
	assert(chromium->sequence[1].keysym == XKB_KEY_c);
	assert(strcmp(chromium->spawn_command, "chromium") == 0);
	sweets_config_destroy(config);

	assert(load_source(
		       "sweets.bind('MOD+b', 'close')\n"
		       "sweets.bind('MOD+b f', 'spawn', 'firefox')\n") == NULL);
}

static void test_resize_actions(void) {
	struct sweets_config *config = load_source(
		"sweets.bind('MOD+equal', 'resize_grow')\n"
		"sweets.bind('MOD+minus', 'resize_shrink')\n"
		"sweets.bind('MOD+Shift+equal', 'resize_grow_vertical')\n"
		"sweets.bind('MOD+Shift+minus', 'resize_shrink_vertical')\n");
	assert(config != NULL);
	uint32_t mod = WLR_MODIFIER_LOGO;
	assert(bound_action(config, mod, XKB_KEY_equal) ==
		SWEETS_ACTION_RESIZE_GROW);
	assert(bound_action(config, mod, XKB_KEY_minus) ==
		SWEETS_ACTION_RESIZE_SHRINK);
	assert(bound_action(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_equal) ==
		SWEETS_ACTION_RESIZE_GROW_VERTICAL);
	assert(bound_action(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_minus) ==
		SWEETS_ACTION_RESIZE_SHRINK_VERTICAL);
	sweets_config_destroy(config);
}

static void test_special_actions(void) {
	struct sweets_config *config =
		load_source("sweets.bind('MOD+s', 'special_toggle')\n"
			    "sweets.bind('MOD+Shift+s', 'special_move')\n"
			    "sweets.bind('MOD+x', 'scratchpad_toggle')\n"
			    "sweets.bind('MOD+Shift+x', 'scratchpad_move')\n");
	assert(config != NULL);
	uint32_t mod = WLR_MODIFIER_LOGO;
	assert(bound_action(config, mod, XKB_KEY_s) ==
		SWEETS_ACTION_SPECIAL_TOGGLE);
	assert(bound_action(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_s) ==
		SWEETS_ACTION_SPECIAL_MOVE);
	assert(bound_action(config, mod, XKB_KEY_x) ==
		SWEETS_ACTION_SPECIAL_TOGGLE);
	assert(bound_action(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_x) ==
		SWEETS_ACTION_SPECIAL_MOVE);
	sweets_config_destroy(config);
}

static void test_explicit_config_uses_emergency_bindings_when_empty(void) {
	uint32_t mod = WLR_MODIFIER_LOGO;
	uint32_t shift = mod | WLR_MODIFIER_SHIFT;

	struct sweets_config *config = load_source("\n");
	assert(config != NULL);
	assert(bound_action(config, mod, XKB_KEY_Return) ==
		SWEETS_ACTION_SPAWN);
	assert(bound_action(config, mod, XKB_KEY_q) == SWEETS_ACTION_CLOSE);
	assert(bound_action(config, shift, XKB_KEY_q) == SWEETS_ACTION_QUIT);
	assert(bound_action(config, shift, XKB_KEY_r) == SWEETS_ACTION_RELOAD);
	assert(bound_action(config, mod, XKB_KEY_l) == SWEETS_ACTION_NONE);
	sweets_config_destroy(config);

	struct sweets_config *custom =
		load_source("sweets.bind('MOD+Return', 'spawn', 'foot')\n");
	assert(custom != NULL);
	assert(bound_action(custom, mod, XKB_KEY_q) == SWEETS_ACTION_NONE);
	sweets_config_destroy(custom);
}

static void test_layered_default_and_user_config(void) {
	uint32_t mod = WLR_MODIFIER_LOGO;
	uint32_t alt = WLR_MODIFIER_ALT;

	char *home = make_temp_dir();
	assert(setenv("XDG_CONFIG_HOME", home, 1) == 0);
	struct sweets_config *defaults = sweets_config_load(NULL);
	assert(defaults != NULL);
	assert(defaults->smart_gaps);
	assert(bound_action(defaults, mod, XKB_KEY_q) == SWEETS_ACTION_CLOSE);
	assert(bound_action(defaults, mod, XKB_KEY_l) ==
		SWEETS_ACTION_FOCUS_RIGHT);
	sweets_config_destroy(defaults);
	remove_user_config_home(home, false);
	free(home);

	home = make_temp_dir();
	write_user_config(home,
		"sweets.general({ mod_key = 'ALT' })\n"
		"sweets.gaps({ smart = false })\n"
		"sweets.bind('MOD+Return', 'spawn', 'alacritty')\n"
		"sweets.bind('MOD+l', 'close')\n");
	assert(setenv("XDG_CONFIG_HOME", home, 1) == 0);
	struct sweets_config *layered = sweets_config_load(NULL);
	assert(layered != NULL);
	assert(layered->mod_key == WLR_MODIFIER_ALT);
	assert(!layered->smart_gaps);
	assert(bound_action(layered, mod, XKB_KEY_q) == SWEETS_ACTION_NONE);
	assert(bound_action(layered, alt, XKB_KEY_q) == SWEETS_ACTION_CLOSE);
	assert(bound_action(layered, alt, XKB_KEY_l) == SWEETS_ACTION_CLOSE);
	const struct sweets_keybinding *spawn =
		bound_binding(layered, alt, XKB_KEY_Return);
	assert(spawn != NULL);
	assert(spawn->action == SWEETS_ACTION_SPAWN);
	assert(strcmp(spawn->spawn_command, "alacritty") == 0);
	sweets_config_destroy(layered);
	remove_user_config_home(home, true);
	free(home);
	unsetenv("XDG_CONFIG_HOME");
}

static void test_defaults(void) {
	struct sweets_config *config = sweets_config_default();
	assert(config != NULL);
	assert(close_enough(config->reorder_ratio, 0.1f));
	assert(config->drag_center_cursor);
	assert(config->keyboard_numlock);
	assert(config->anim_enabled);
	assert(config->anim_window_open_type == SWEETS_ANIM_WINDOW_OPEN_FADE);
	assert(close_enough(config->anim_window_open_initial_scale, 0.8f));
	assert(config->anim_window_close_enabled);
	assert(config->anim_window_close_ms == 200);
	sweets_config_destroy(config);
}

// The inclusive bounds must parse: a float-typed limit once rejected 0.1/0.9
static void test_reorder_ratio_bounds(void) {
	struct sweets_config *low =
		load_source("sweets.layout({ reorder_ratio = 0.1 })\n");
	assert(low != NULL);
	assert(close_enough(low->reorder_ratio, 0.1f));
	sweets_config_destroy(low);

	struct sweets_config *high =
		load_source("sweets.layout({ reorder_ratio = 0.9 })\n");
	assert(high != NULL);
	assert(close_enough(high->reorder_ratio, 0.9f));
	sweets_config_destroy(high);
}

static void test_notify_config(void) {
	struct sweets_config *config = load_source(
		"sweets.notify({ background = '#11223344', text = '#FFEEDD', "
		"accent = '#0A0B0C', font = 'JetBrains Mono 11' })\n");
	assert(config != NULL);
	assert(close_enough(config->notify_background[0], 0x11 / 255.0f));
	assert(close_enough(config->notify_background[3], 0x44 / 255.0f));
	assert(close_enough(config->notify_text[0], 0xFF / 255.0f));
	assert(close_enough(config->notify_text[2], 0xDD / 255.0f));
	assert(close_enough(config->notify_accent[1], 0x0B / 255.0f));
	assert(strcmp(config->notify_font, "JetBrains Mono 11") == 0);
	sweets_config_destroy(config);

	struct sweets_config *partial =
		load_source("sweets.notify({ accent = '#FF0000' })\n");
	assert(partial != NULL);
	assert(close_enough(partial->notify_accent[0], 1.0f));
	assert(partial->notify_font == NULL);
	sweets_config_destroy(partial);

	assert(load_source("sweets.notify({ background = 'nothex' })\n") ==
		NULL);
}

// Load source through the reporting path, returning the captured error
static struct sweets_config *load_source_report(
	const char *source, struct sweets_config_error *error) {
	char path[] = "/tmp/sweets-config-err-XXXXXX";
	int fd = mkstemp(path);
	assert(fd >= 0);
	FILE *file = fdopen(fd, "w");
	assert(file != NULL);
	assert(fputs(source, file) >= 0);
	assert(fclose(file) == 0);

	struct sweets_config *config = sweets_config_load_report(path, error);
	assert(unlink(path) == 0);
	return config;
}

static void test_config_error_report(void) {
	// A syntax error is captured with the offending line
	struct sweets_config_error error = {0};
	struct sweets_config *broken = load_source_report(
		"sweets.general({\n  mod_key = 'SUPER'\n  bad =\n", &error);
	assert(broken == NULL);
	assert(error.set);
	assert(error.message != NULL);
	assert(error.line == 3);

	// A bad value raised via luaL_error is captured the same way
	struct sweets_config_error value_error = {0};
	struct sweets_config *bad_value = load_source_report(
		"sweets.general({ background = 'nothex' })\n", &value_error);
	assert(bad_value == NULL);
	assert(value_error.set);
	assert(strstr(value_error.message, "background") != NULL);
	assert(value_error.line == 1);

	// Setting a new error frees the old one; clearing resets to unset
	assert(sweets_config_error_set(&error, "/tmp/x", "/tmp/x:7: boom"));
	assert(error.line == 7);
	sweets_config_error_clear(&error);
	assert(!error.set);
	assert(error.message == NULL);
	sweets_config_error_clear(&value_error);

	// A valid config leaves the error struct untouched (caller clears)
	struct sweets_config_error ok_error = {0};
	struct sweets_config *good =
		load_source_report("sweets.gaps({ inner = 4 })\n", &ok_error);
	assert(good != NULL);
	assert(!ok_error.set);
	sweets_config_destroy(good);
}

static char *make_include_dir(void) {
	char *path = strdup("/tmp/sweets-include-XXXXXX");
	assert(path != NULL);
	assert(mkdtemp(path) != NULL);
	return path;
}

static void write_in_dir(const char *dir, const char *rel, const char *src) {
	char path[PATH_MAX];
	assert(snprintf(path, sizeof(path), "%s/%s", dir, rel) <
		(int)sizeof(path));
	FILE *file = fopen(path, "w");
	assert(file != NULL);
	assert(fputs(src, file) >= 0);
	assert(fclose(file) == 0);
}

static void rm_in_dir(const char *dir, const char *rel) {
	char path[PATH_MAX];
	assert(snprintf(path, sizeof(path), "%s/%s", dir, rel) <
		(int)sizeof(path));
	assert(unlink(path) == 0);
}

static struct sweets_config *load_main(const char *dir) {
	char path[PATH_MAX];
	assert(snprintf(path, sizeof(path), "%s/sweets.lua", dir) <
		(int)sizeof(path));
	return sweets_config_load(path);
}

static void test_include_relative(void) {
	char *dir = make_include_dir();
	write_in_dir(dir, "extra.lua", "sweets.bind('MOD+z', 'close')\n");
	write_in_dir(dir, "sweets.lua",
		"sweets.include('extra.lua')\n"
		"sweets.bind('MOD+Return', 'spawn', 'foot')\n");

	struct sweets_config *config = load_main(dir);
	assert(config != NULL);
	assert(bound_action(config, WLR_MODIFIER_LOGO, XKB_KEY_z) ==
		SWEETS_ACTION_CLOSE);
	assert(bound_action(config, WLR_MODIFIER_LOGO, XKB_KEY_Return) ==
		SWEETS_ACTION_SPAWN);
	sweets_config_destroy(config);

	rm_in_dir(dir, "extra.lua");
	rm_in_dir(dir, "sweets.lua");
	assert(rmdir(dir) == 0);
	free(dir);
}

static void test_include_nested(void) {
	char *dir = make_include_dir();
	char sub[PATH_MAX];
	assert(snprintf(sub, sizeof(sub), "%s/sub", dir) < (int)sizeof(sub));
	assert(mkdir(sub, 0700) == 0);
	write_in_dir(dir, "sub/a.lua",
		"sweets.include('b.lua')\n"
		"sweets.bind('MOD+z', 'close')\n");
	write_in_dir(dir, "sub/b.lua", "sweets.bind('MOD+x', 'close')\n");
	write_in_dir(dir, "sweets.lua", "sweets.include('sub/a.lua')\n");

	struct sweets_config *config = load_main(dir);
	assert(config != NULL);
	assert(bound_action(config, WLR_MODIFIER_LOGO, XKB_KEY_z) ==
		SWEETS_ACTION_CLOSE);
	assert(bound_action(config, WLR_MODIFIER_LOGO, XKB_KEY_x) ==
		SWEETS_ACTION_CLOSE);
	sweets_config_destroy(config);

	rm_in_dir(dir, "sub/a.lua");
	rm_in_dir(dir, "sub/b.lua");
	assert(rmdir(sub) == 0);
	rm_in_dir(dir, "sweets.lua");
	assert(rmdir(dir) == 0);
	free(dir);
}

static void test_include_cycle_and_dedupe(void) {
	char *dir = make_include_dir();
	write_in_dir(dir, "a.lua",
		"sweets.exec_once('cmd_a')\n"
		"sweets.include('b.lua')\n");
	write_in_dir(dir, "b.lua",
		"sweets.exec_once('cmd_b')\n"
		"sweets.include('a.lua')\n");
	write_in_dir(dir, "sweets.lua",
		"sweets.include('a.lua')\n"
		"sweets.include('a.lua')\n");

	struct sweets_config *config = load_main(dir);
	assert(config != NULL);
	assert(config->startup_command_count == 2);
	assert(strcmp(config->startup_commands[0].command, "cmd_a") == 0);
	assert(strcmp(config->startup_commands[1].command, "cmd_b") == 0);
	sweets_config_destroy(config);

	rm_in_dir(dir, "a.lua");
	rm_in_dir(dir, "b.lua");
	rm_in_dir(dir, "sweets.lua");
	assert(rmdir(dir) == 0);
	free(dir);
}

static void test_include_sources(void) {
	char *dir = make_include_dir();
	write_in_dir(dir, "extra.lua", "sweets.bind('MOD+z', 'close')\n");
	write_in_dir(dir, "sweets.lua", "sweets.include('extra.lua')\n");

	struct sweets_config *config = load_main(dir);
	assert(config != NULL);
	assert(config->source_count == 2);

	bool has_main = false;
	bool has_extra = false;
	for (size_t i = 0; i < config->source_count; i++) {
		const char *slash = strrchr(config->sources[i], '/');
		const char *base =
			slash != NULL ? slash + 1 : config->sources[i];
		if (strcmp(base, "sweets.lua") == 0) {
			has_main = true;
		}
		if (strcmp(base, "extra.lua") == 0) {
			has_extra = true;
		}
	}
	assert(has_main);
	assert(has_extra);
	sweets_config_destroy(config);

	rm_in_dir(dir, "extra.lua");
	rm_in_dir(dir, "sweets.lua");
	assert(rmdir(dir) == 0);
	free(dir);
}

static void test_include_missing_errors(void) {
	char *dir = make_include_dir();
	write_in_dir(dir, "sweets.lua", "sweets.include('nope.lua')\n");

	assert(load_main(dir) == NULL);

	rm_in_dir(dir, "sweets.lua");
	assert(rmdir(dir) == 0);
	free(dir);
}

static void test_include_depth_limit(void) {
	char *dir = make_include_dir();
	for (int i = 0; i < 20; i++) {
		char name[32];
		char src[64];
		assert(snprintf(name, sizeof(name), "f%d.lua", i) <
			(int)sizeof(name));
		if (i < 19) {
			assert(snprintf(src, sizeof(src),
				       "sweets.include('f%d.lua')\n",
				       i + 1) < (int)sizeof(src));
		} else {
			src[0] = '\0';
		}
		write_in_dir(dir, name, src);
	}
	write_in_dir(dir, "sweets.lua", "sweets.include('f0.lua')\n");

	assert(load_main(dir) == NULL);

	for (int i = 0; i < 20; i++) {
		char name[32];
		assert(snprintf(name, sizeof(name), "f%d.lua", i) <
			(int)sizeof(name));
		rm_in_dir(dir, name);
	}
	rm_in_dir(dir, "sweets.lua");
	assert(rmdir(dir) == 0);
	free(dir);
}

int main(void) {
	test_separate_config_sections();
	test_input_rules();
	test_switch_bindings();
	test_layout_cycle();
	test_defaults();
	test_reorder_ratio_bounds();
	test_monitor_config();
	test_monitor_transaction();
	test_workspace_config();
	test_env_config();
	test_env_transaction();
	test_env_apply_failure_rolls_back();
	test_exec_once_config();
	test_view_rules();
	test_workspace_mode();
	test_bindings_replace_existing_keys();
	test_key_sequences();
	test_resize_actions();
	test_special_actions();
	test_explicit_config_uses_emergency_bindings_when_empty();
	test_layered_default_and_user_config();
	test_config_error_report();
	test_notify_config();
	test_include_relative();
	test_include_nested();
	test_include_cycle_and_dedupe();
	test_include_sources();
	test_include_missing_errors();
	test_include_depth_limit();
	return 0;
}
