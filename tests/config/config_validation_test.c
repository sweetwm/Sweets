#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#include "config/config.h"

static struct sweets_config *load_source(const char *source) {
	char path[] = "/tmp/sweets-config-validation-test-XXXXXX";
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

static void test_monitor_numeric_helpers(void) {
	struct sweets_monitor_config monitor = {0};
	assert(!sweets_monitor_config_set_scale(&monitor, NAN));
	assert(!sweets_monitor_config_set_scale(&monitor, INFINITY));
	assert(!sweets_monitor_config_set_scale(&monitor, -INFINITY));
	assert(!sweets_monitor_config_set_scale(&monitor, 0.099));
	assert(!sweets_monitor_config_set_scale(&monitor, 16.001));
	assert(sweets_monitor_config_set_scale(&monitor, 1.5));

	int refresh_mhz = 0;
	assert(!sweets_monitor_refresh_from_hz(NAN, &refresh_mhz));
	assert(!sweets_monitor_refresh_from_hz(INFINITY, &refresh_mhz));
	assert(!sweets_monitor_refresh_from_hz(-INFINITY, &refresh_mhz));
	assert(!sweets_monitor_refresh_from_hz(0.0, &refresh_mhz));
	assert(!sweets_monitor_refresh_from_hz(0.0004, &refresh_mhz));
	assert(!sweets_monitor_refresh_from_hz(1000.001, &refresh_mhz));
	assert(sweets_monitor_refresh_from_hz(59.94, &refresh_mhz));
	assert(refresh_mhz == 59940);
}

int main(void) {
	test_monitor_numeric_helpers();
	assert(load_source("sweets.layout({ border = 3 })\n") == NULL);
	assert(load_source("sweets.layout({ gaps = 8 })\n") == NULL);
	assert(load_source("sweets.gaps({ smart = 1 })\n") == NULL);
	assert(load_source("sweets.gaps({ inner = -1 })\n") == NULL);
	assert(load_source("sweets.gaps({ outer = 4097 })\n") == NULL);
	assert(load_source("sweets.border({ border_focused = '#ffffff' })\n") ==
		NULL);
	assert(load_source("sweets.border({ width = 65 })\n") == NULL);
	assert(load_source("sweets.border({ smart = 1 })\n") == NULL);
	assert(load_source("sweets.layout({ master = 0 })\n") == NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 0.05 })\n") ==
		NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 1.5 })\n") == NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 'half' })\n") ==
		NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 0/0 })\n") == NULL);
	assert(load_source("sweets.layout({ reorder_ratio = math.huge })\n") ==
		NULL);
	assert(load_source("sweets.layout({ reorder_ratio = -math.huge })\n") ==
		NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 1e9999 })\n") ==
		NULL);
	assert(load_source("sweets.layout({ reorder_ratio = 1e-9999 })\n") ==
		NULL);
	assert(load_source("sweets.layout({ default = 'spiral' })\n") == NULL);
	// "tabbed" is not a layout name
	assert(load_source("sweets.layout({ default = 'tabbed' })\n") == NULL);
	assert(load_source("sweets.layout({ tabs = 'yes' })\n") == NULL);
	assert(load_source("sweets.bind('MOD+m', 'layout', 'spiral')\n") ==
		NULL);
	// Cycle-list rejections: bad type, empty, unknown name, duplicate
	assert(load_source("sweets.layout({ cycle = 'tile' })\n") == NULL);
	assert(load_source("sweets.layout({ cycle = {} })\n") == NULL);
	assert(load_source("sweets.layout({ cycle = {'tile', 42} })\n") ==
		NULL);
	assert(load_source("sweets.layout({ cycle = {'tile', 'spiral'} })\n") ==
		NULL);
	assert(load_source("sweets.layout({ cycle = {'tile', 'tile'} })\n") ==
		NULL);
	// Bad cycle_layout direction is rejected
	assert(load_source(
		       "sweets.bind('MOD+w', 'cycle_layout', 'sideways')\n") ==
		NULL);
	// workspace_switch is a table now, not a bare duration
	assert(load_source("sweets.animations({ workspace_switch = 320 })\n") ==
		NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ duration = -1 } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ duration = 5001 } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ duration = 1.5 } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ direction = 'diagonal' } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ direction = 1 } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ enabled = 1 } })\n") == NULL);
	assert(load_source("sweets.animations({ speed = 2 })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ speed = 2 } })\n") == NULL);
	assert(load_source("sweets.animations({ enabled = 1 })\n") == NULL);
	// curve: wrong count, out-of-range x, wrong type all rejected
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = '0.1,0.2,0.3' } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = '1.5,0,0.5,1' } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = {0.1, 0.2, 0.3} } })\n") == NULL);
	assert(load_source(
		       "sweets.animations({ workspace_switch = "
		       "{ curve = {0.1, 0.2, 0.3, 0.4, 0.5} } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = {0.1, 0.2, 0.3, 0.4, foo = 1} } })\n") ==
		NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = 42 } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = {0/0, 0, 0.5, 1} } })\n") == NULL);
	assert(load_source("sweets.animations({ workspace_switch = "
			   "{ curve = '0,inf,0.5,1' } })\n") == NULL);
	// a valid overshoot curve (y past 1) loads fine
	struct sweets_config *overshoot =
		load_source("sweets.animations({ workspace_switch = "
			    "{ curve = '0.34,1.56,0.64,1.0' } })\n");
	assert(overshoot != NULL);
	sweets_config_destroy(overshoot);
	// window_open block: same validation, and it takes no direction
	assert(load_source("sweets.animations({ window_open = 150 })\n") ==
		NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ duration = 5001 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ direction = 'auto' } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ type = 'popin' } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ type = 1 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ initial_scale = 0.09 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ initial_scale = 1.01 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ initial_scale = 'small' } })\n") == NULL);
	assert(load_source("sweets.animations({ window_open = "
			   "{ curve = '1,2,3' } })\n") == NULL);
	struct sweets_config *open =
		load_source("sweets.animations({ window_open = "
			    "{ enabled = false, type = 'zoom', "
			    "initial_scale = 0.1, duration = 0 } })\n");
	assert(open != NULL);
	assert(open->anim_window_open_type == SWEETS_ANIM_WINDOW_OPEN_ZOOM);
	assert(open->anim_window_open_initial_scale == 0.1f);
	sweets_config_destroy(open);
	// window_close block: same validation; no direction, no type
	assert(load_source("sweets.animations({ window_close = 150 })\n") ==
		NULL);
	assert(load_source("sweets.animations({ window_close = "
			   "{ duration = 5001 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_close = "
			   "{ duration = -1 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_close = "
			   "{ direction = 'auto' } })\n") == NULL);
	assert(load_source("sweets.animations({ window_close = "
			   "{ type = 'fade' } })\n") == NULL);
	assert(load_source("sweets.animations({ window_close = "
			   "{ enabled = 1 } })\n") == NULL);
	assert(load_source("sweets.animations({ window_close = "
			   "{ curve = '1,2,3' } })\n") == NULL);
	struct sweets_config *close_anim =
		load_source("sweets.animations({ window_close = "
			    "{ enabled = false, duration = 0 } })\n");
	assert(close_anim != NULL);
	assert(!close_anim->anim_window_close_enabled);
	assert(close_anim->anim_window_close_ms == 0);
	sweets_config_destroy(close_anim);
	assert(load_source("sweets.special({ dim = 'nope' })\n") == NULL);
	assert(load_source("sweets.special({ opacity = 0.5 })\n") == NULL);
	assert(load_source("sweets.general({ mod_key = 42 })\n") == NULL);
	assert(load_source("sweets.general({ workspace_count = 0 })\n") ==
		NULL);
	assert(load_source("sweets.general({ workspace_count = 11 })\n") ==
		NULL);
	assert(load_source("sweets.general({ workspace_count = 3.5 })\n") ==
		NULL);
	assert(load_source("sweets.general({ workspace_count = 'five' })\n") ==
		NULL);
	assert(load_source("sweets.pointer({ follow_focus = 1 })\n") == NULL);
	assert(load_source("sweets.pointer({ hide = true })\n") == NULL);
	assert(load_source("sweets.input({ tap = 1 })\n") == NULL);
	assert(load_source("sweets.input({ accel_speed = -1.1 })\n") == NULL);
	assert(load_source("sweets.input({ accel_speed = 1.1 })\n") == NULL);
	assert(load_source("sweets.input({ accel_speed = 0/0 })\n") == NULL);
	assert(load_source("sweets.input({ accel_speed = math.huge })\n") ==
		NULL);
	assert(load_source("sweets.input({ accel_speed = -math.huge })\n") ==
		NULL);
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
	assert(load_source("sweets.bind('a b c d e f g h i', 'close')\n") ==
		NULL);
	assert(load_source("sweets.keyboard({ numlock = 1 })\n") == NULL);
	assert(load_source("sweets.keyboard({ numpad = true })\n") == NULL);
	assert(load_source("sweets.keyboard({ repeat_rate = -1 })\n") == NULL);
	assert(load_source("sweets.keyboard({ repeat_rate = 99999 })\n") ==
		NULL);
	assert(load_source("sweets.keyboard({ repeat_delay = -1 })\n") == NULL);
	assert(load_source("sweets.keyboard({ repeat_rate = 1.5 })\n") == NULL);
	assert(load_source("sweets.keyboard({ layout = 42 })\n") == NULL);
	assert(load_source("sweets.keyboard({ layout = '' })\n") == NULL);
	assert(load_source("sweets.keyboard({ layout = 'u\\0s' })\n") == NULL);
	assert(load_source("sweets.keyboard({ layout = 'not-a-layout' })\n") ==
		NULL);
	assert(load_source("sweets.keyboard({ options = 42 })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { x = 0 })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { position = { 0 } })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { scale = 0 })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { scale = 16.001 })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { scale = 0/0 })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { scale = math.huge })\n") ==
		NULL);
	assert(load_source(
		       "sweets.monitor('DP-1', { mode = { 0, 1440 } })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { refresh_hz = 60 })\n") ==
		NULL);
	assert(load_source("sweets.monitor('DP-1', { mode = { 1920, 1080 }, "
			   "refresh_hz = 0/0 })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { mode = { 1920, 1080 }, "
			   "refresh_hz = math.huge })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { mode = { 1920, 1080 }, "
			   "refresh_hz = -math.huge })\n") == NULL);
	assert(load_source("sweets.monitor('DP-1', { mode = { 1920, 1080 }, "
			   "refresh_hz = 1000.001 })\n") == NULL);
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
	assert(load_source("sweets.rule('foo')\n") == NULL);
	assert(load_source("sweets.rule({})\n") == NULL);
	assert(load_source("sweets.rule({ monitor = 'DP-1' })\n") == NULL);
	assert(load_source("sweets.rule({ workspace = 2 })\n") == NULL);
	assert(load_source("sweets.rule({ backend = 'wayland' })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 42 })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = '' })\n") == NULL);
	assert(load_source("sweets.rule({ title = '' })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', monitor = '' })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', workspace = 0 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', workspace = 11 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', floating = 1 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', focus = 'yes' })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = 900 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { 900 } })\n") ==
		NULL);
	assert(load_source(
		       "sweets.rule({ app_id = 'x', size = { 0, 700 } })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { 900, 99999 } "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { 'a', 'b' } "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { -0.5, 0.5 } "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { 0/0, 0.5 } "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { math.huge, "
			   "0.5 } })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', size = { 0.5, "
			   "32767.001 } })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = 'middle' "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = 42 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = { 100 } "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = { -1, 0 } "
			   "})\n") == NULL);
	assert(load_source(
		       "sweets.rule({ app_id = 'x', position = { 0, 99999 } "
		       "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = { 0/0, 0 } "
			   "})\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = { 0, "
			   "math.huge } })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', position = { 0, "
			   "32767.001 } })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', maximized = 1 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ maximized = true })\n") == NULL);
	assert(load_source("sweets.rule({ app_id = 'x', fullscreen = 1 })\n") ==
		NULL);
	assert(load_source("sweets.rule({ app_id = 'x', maximized = true, "
			   "fullscreen = true })\n") == NULL);
	return 0;
}
