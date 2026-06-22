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
		"workspace_move_follow = true, "
		"focus_cross_monitor = false, "
		"move_cross_monitor = false, "
		"drag_center_cursor = false })\n"
		"sweets.layout({ master = 60, new_window = 'stack', "
		"reorder_ratio = 0.6 })\n"
		"sweets.gaps({ inner = 6, outer = 12, smart = true })\n"
		"sweets.border({ width = 4, focused = '#11223344', "
		"unfocused = 'AABBCC', urgent = '#FF0000' })\n"
		"sweets.keyboard({ numlock = false, repeat_rate = 50, "
		"repeat_delay = 250 })\n"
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
	assert(config->workspace_move_follow);
	assert(!config->focus_cross_monitor);
	assert(!config->move_cross_monitor);
	assert(!config->drag_center_cursor);
	assert(config->gap_inner == 6);
	assert(config->gap_outer == 12);
	assert(config->smart_gaps);
	assert(config->master_percent == 60);
	assert(close_enough(config->reorder_ratio, 0.6f));
	assert(config->new_window == SWEETS_NEW_WINDOW_STACK);
	assert(config->border_width == 4);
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
	assert(!config->keyboard_numlock);
	assert(config->keyboard_repeat_rate == 50);
	assert(config->keyboard_repeat_delay == 250);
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
		"sweets.bindswitch('lid:open', 'sweetsctl output all power "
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

	assert(setenv("GTK_IM_MODULE", "original", 1) == 0);
	assert(sweets_config_apply_env(config));
	assert(strcmp(getenv("GTK_IM_MODULE"), "fcitx") == 0);
	assert(strcmp(getenv("MOZ_ENABLE_WAYLAND"), "1") == 0);
	unsetenv("GTK_IM_MODULE");
	unsetenv("MOZ_ENABLE_WAYLAND");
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

static void test_workspace_mode(void) {
	struct sweets_config *defaults = load_source("\n");
	assert(defaults != NULL);
	assert(defaults->workspace_mode == SWEETS_WORKSPACE_SHARED);
	assert(!defaults->workspace_move_follow);
	assert(defaults->focus_cross_monitor);
	assert(defaults->move_cross_monitor);
	assert(defaults->pointer_follow_focus_restore);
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
		if (config->bindings[i].modifiers == mods &&
			config->bindings[i].keysym == sym) {
			return &config->bindings[i];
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

static void test_rejects_misplaced_and_invalid_fields(void) {
	assert(load_source("sweets.layout({ border = 3 })\n") == NULL);
	assert(load_source("sweets.layout({ gaps = 8 })\n") == NULL);
	assert(load_source("sweets.gaps({ smart = 1 })\n") == NULL);
	assert(load_source("sweets.gaps({ inner = -1 })\n") == NULL);
	assert(load_source("sweets.gaps({ outer = 4097 })\n") == NULL);
	assert(load_source("sweets.border({ border_focused = '#ffffff' })\n") ==
		NULL);
	assert(load_source("sweets.border({ width = 65 })\n") == NULL);
	assert(load_source("sweets.layout({ master = 0 })\n") == NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 0.05 })\n") ==
		NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 1.5 })\n") == NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 'half' })\n") ==
		NULL);
	assert(load_source("sweets.general({ mod_key = 42 })\n") == NULL);
	assert(load_source("sweets.pointer({ follow_focus = 1 })\n") == NULL);
	assert(load_source("sweets.pointer({ hide = true })\n") == NULL);
	assert(load_source("sweets.input({ tap = 1 })\n") == NULL);
	assert(load_source("sweets.input({ accel_speed = -1.1 })\n") == NULL);
	assert(load_source("sweets.input({ accel_speed = 1.1 })\n") == NULL);
	assert(load_source("sweets.input({ accel_profile = 'fast' })\n") ==
		NULL);
	assert(load_source("sweets.input({ scroll = true })\n") == NULL);
	assert(load_source("sweets.input('trackpad', { tap = true })\n") ==
		NULL);
	assert(load_source("sweets.input('', { tap = true })\n") == NULL);
	assert(load_source("sweets.input('name:', { tap = true })\n") == NULL);
	assert(load_source("sweets.input('mouse')\n") == NULL);
	assert(load_source("sweets.input(4, { tap = true })\n") == NULL);
	assert(load_source("sweets.bindswitch('lid', 'veila')\n") == NULL);
	assert(load_source("sweets.bindswitch('lid:sideways', 'veila')\n") ==
		NULL);
	assert(load_source("sweets.bindswitch('invalid:on', 'veila')\n") ==
		NULL);
	assert(load_source("sweets.bindswitch(42, 'veila')\n") == NULL);
	assert(load_source("sweets.bindswitch('lid:closed', 42)\n") == NULL);
	assert(load_source("sweets.keyboard({ numlock = 1 })\n") == NULL);
	assert(load_source("sweets.keyboard({ numpad = true })\n") == NULL);
	assert(load_source("sweets.keyboard({ repeat_rate = -1 })\n") == NULL);
	assert(load_source("sweets.keyboard({ repeat_rate = 99999 })\n") ==
		NULL);
	assert(load_source("sweets.keyboard({ repeat_delay = -1 })\n") == NULL);
	assert(load_source("sweets.keyboard({ repeat_rate = 1.5 })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { x = 0 })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { position = { 0 } })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { scale = 0 })\n") == NULL);
	assert(load_source(
		       "sweets.monitor('DP-1', { mode = { 0, 1440 } })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { refresh_hz = 60 })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { transform = 'sideways' "
			   "})\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { enabled = 1 })\n") ==
		NULL);
	assert(load_source("sweets.workspace(0, { monitor = 'DP-1' })\n") ==
		NULL);
	assert(load_source("sweets.workspace(11, { monitor = 'DP-1' })\n") ==
		NULL);
	assert(load_source("sweets.workspace(1, { output = 'DP-1' })\n") ==
		NULL);
	assert(load_source("sweets.workspace(1, { monitor = 42 })\n") == NULL);
	assert(load_source("sweets.env('', '1')\n") == NULL);
	assert(load_source("sweets.env('BAD=NAME', '1')\n") == NULL);
	assert(load_source("sweets.env(42, '1')\n") == NULL);
	assert(load_source("sweets.env('GOOD', true)\n") == NULL);
	assert(load_source("sweets.env('BAD\\0NAME', '1')\n") == NULL);
	assert(load_source("sweets.env('GOOD', 'BAD\\0VALUE')\n") == NULL);
	assert(load_source("sweets.exec_once('')\n") == NULL);
	assert(load_source("sweets.exec_once(42)\n") == NULL);
}

static void test_defaults(void) {
	struct sweets_config *config = sweets_config_default();
	assert(config != NULL);
	assert(close_enough(config->reorder_ratio, 0.1f));
	assert(config->drag_center_cursor);
	assert(config->keyboard_numlock);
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

int main(void) {
	test_separate_config_sections();
	test_input_rules();
	test_switch_bindings();
	test_defaults();
	test_reorder_ratio_bounds();
	test_monitor_config();
	test_workspace_config();
	test_env_config();
	test_exec_once_config();
	test_workspace_mode();
	test_bindings_replace_existing_keys();
	test_explicit_config_uses_emergency_bindings_when_empty();
	test_layered_default_and_user_config();
	test_rejects_misplaced_and_invalid_fields();
	return 0;
}
