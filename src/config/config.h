#ifndef SWEETS_CONFIG_H
#define SWEETS_CONFIG_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <wayland-server-protocol.h>
#include <xkbcommon/xkbcommon.h>

#include "anim/bezier.h"
#include "config/error.h"
#include "layout/registry.h"

#define SWEETS_REORDER_RATIO_MIN 0.1
#define SWEETS_REORDER_RATIO_MAX 0.9

#define SWEETS_MAX_MODE_SIZE 32767

#define SWEETS_MAX_KEY_SEQUENCE_STEPS 8

// Highest workspace count the config can request
// compile-time SWEETS_WORKSPACE_COUNT (asserted in workspace.c)
#define SWEETS_CONFIG_WORKSPACE_MAX 10

enum sweets_action {
	SWEETS_ACTION_NONE,
	SWEETS_ACTION_SPAWN,
	SWEETS_ACTION_CLOSE,
	SWEETS_ACTION_QUIT,
	SWEETS_ACTION_RELOAD,
	SWEETS_ACTION_DISMISS_ERROR,
	SWEETS_ACTION_FOCUS_NEXT,
	SWEETS_ACTION_FOCUS_PREV,
	SWEETS_ACTION_FOCUS_LEFT,
	SWEETS_ACTION_FOCUS_RIGHT,
	SWEETS_ACTION_FOCUS_UP,
	SWEETS_ACTION_FOCUS_DOWN,
	SWEETS_ACTION_MOVE_LEFT,
	SWEETS_ACTION_MOVE_RIGHT,
	SWEETS_ACTION_MOVE_UP,
	SWEETS_ACTION_MOVE_DOWN,
	SWEETS_ACTION_MOVE_EJECT_LEFT,
	SWEETS_ACTION_MOVE_EJECT_RIGHT,
	SWEETS_ACTION_MOVE_EJECT_UP,
	SWEETS_ACTION_MOVE_EJECT_DOWN,
	SWEETS_ACTION_TOGGLE_FLOATING,
	SWEETS_ACTION_TOGGLE_FULLSCREEN,
	SWEETS_ACTION_TOGGLE_MAXIMIZE,
	SWEETS_ACTION_MINIMIZE,
	SWEETS_ACTION_UNMINIMIZE,
	SWEETS_ACTION_WORKSPACE_SWITCH,
	SWEETS_ACTION_WORKSPACE_MOVE,
	SWEETS_ACTION_SPECIAL_TOGGLE,
	SWEETS_ACTION_SPECIAL_MOVE,
	SWEETS_ACTION_RESIZE_GROW,
	SWEETS_ACTION_RESIZE_SHRINK,
	SWEETS_ACTION_RESIZE_GROW_VERTICAL,
	SWEETS_ACTION_RESIZE_SHRINK_VERTICAL,
	SWEETS_ACTION_LAYOUT_SET,
	SWEETS_ACTION_LAYOUT_CYCLE,
	SWEETS_ACTION_MASTER_POSITION_SET,
	SWEETS_ACTION_MASTER_POSITION_CYCLE,
	SWEETS_ACTION_GRID_BALANCE,
	SWEETS_ACTION_GROUP_TOGGLE,
	SWEETS_ACTION_TAB_CYCLE,
	SWEETS_ACTION_TAB_MOVE,
	SWEETS_ACTION_TAB_EJECT,
};

struct sweets_key_combo {
	uint32_t modifiers; // wlr modifier mask
	xkb_keysym_t keysym;
};

struct sweets_keybinding {
	struct sweets_key_combo *sequence; // owned, at least one combo
	size_t sequence_length;
	enum sweets_action action;
	char *spawn_command; // owned; SPAWN only
	int arg;	     // 0-based workspace index for switch/move
};

enum sweets_new_window {
	SWEETS_NEW_WINDOW_MASTER, // becomes the master (dwm-style: default)
	SWEETS_NEW_WINDOW_STACK,  // appended to the stack: master stays put
				  // (xmonad-style)
};

// How workspaces relate to monitors
enum sweets_workspace_mode {
	SWEETS_WORKSPACE_SHARED,
	// dwm-style: every monitor owns an independent set of workspaces
	SWEETS_WORKSPACE_PER_MONITOR,
};

// Axis the workspace-switch slide travels along
enum sweets_anim_direction {
	SWEETS_ANIM_DIR_AUTO, // default: horizontal
	SWEETS_ANIM_DIR_HORIZONTAL,
	SWEETS_ANIM_DIR_VERTICAL,
};

enum sweets_anim_window_open_type {
	SWEETS_ANIM_WINDOW_OPEN_FADE,
	SWEETS_ANIM_WINDOW_OPEN_ZOOM,
};

enum sweets_input_accel_profile {
	SWEETS_INPUT_ACCEL_UNSET,
	SWEETS_INPUT_ACCEL_ADAPTIVE,
	SWEETS_INPUT_ACCEL_FLAT,
};

struct sweets_optional_bool {
	bool configured;
	bool value;
};

struct sweets_input_config {
	struct sweets_optional_bool tap;
	struct sweets_optional_bool tap_drag;
	struct sweets_optional_bool tap_drag_lock;
	struct sweets_optional_bool natural_scroll;
	struct sweets_optional_bool left_handed;
	struct sweets_optional_bool middle_emulation;
	struct sweets_optional_bool disable_while_typing;

	bool has_accel_speed;
	double accel_speed;
	enum sweets_input_accel_profile accel_profile;
};

enum sweets_input_match_kind {
	SWEETS_INPUT_MATCH_POINTER,
	SWEETS_INPUT_MATCH_TOUCHPAD,
	SWEETS_INPUT_MATCH_MOUSE,
	SWEETS_INPUT_MATCH_NAME,
};

struct sweets_input_rule {
	enum sweets_input_match_kind match;
	char *name; // owned substring for SWEETS_INPUT_MATCH_NAME
	struct sweets_input_config settings;
};

enum sweets_switch_type {
	SWEETS_SWITCH_LID,
	SWEETS_SWITCH_TABLET_MODE,
	SWEETS_SWITCH_KEYPAD_SLIDE,
};

struct sweets_switch_binding {
	enum sweets_switch_type type;
	bool enabled;
	char *command; // owned shell command
};

struct sweets_monitor_config {
	char *name; // owned output name, for example "DP-4"

	bool has_position;
	int x;
	int y;

	bool has_mode;
	int width;
	int height;
	int refresh_mhz; // 0 lets the backend choose

	bool has_scale;
	float scale;

	bool has_transform;
	enum wl_output_transform transform;

	bool has_enabled;
	bool enabled; // false powers the output off (DPMS-style)

	bool has_adaptive_sync;
	bool adaptive_sync; // variable refresh rate (VRR), if the output
			    // supports it
};

struct sweets_workspace_config {
	int index;	    // 0-based workspace index
	char *monitor_name; // owned output name
};

struct sweets_env {
	char *name;  // owned environment variable name
	char *value; // owned value
};

struct sweets_startup_command {
	char *command; // owned shell command
};

enum sweets_rule_backend {
	SWEETS_RULE_ANY,
	SWEETS_RULE_XDG,
	SWEETS_RULE_XWAYLAND
};

enum sweets_window_anchor {
	SWEETS_ANCHOR_CENTER,
	SWEETS_ANCHOR_TOP_LEFT,
	SWEETS_ANCHOR_TOP,
	SWEETS_ANCHOR_TOP_RIGHT,
	SWEETS_ANCHOR_LEFT,
	SWEETS_ANCHOR_RIGHT,
	SWEETS_ANCHOR_BOTTOM_LEFT,
	SWEETS_ANCHOR_BOTTOM,
	SWEETS_ANCHOR_BOTTOM_RIGHT
};
struct sweets_view_rule {
	char *app_id;
	char *title;
	char *monitor;
	enum sweets_rule_backend backend;
	bool has_workspace;
	int workspace;
	bool has_floating;
	bool floating;
	bool has_focus;
	bool focus;
	bool has_size; // custom open size, floating windows only
	// > 1 is pixels, 0 < v <= 1 is a fraction of the output
	double width, height;
	// open position, floating windows only: an anchor or { x, y } coords
	bool has_anchor;
	enum sweets_window_anchor anchor;
	bool has_coords;
	// top-left; > 1 is pixels, 0 <= v <= 1 is a fraction of the output
	double coords_x, coords_y;
	bool has_maximized; // open the window maximized
	bool maximized;
	bool has_fullscreen; // open the window fullscreen
	bool fullscreen;
};

// Typed config consumed outside src/config/
struct sweets_config {
	uint32_t mod_key; // expands the "MOD" token in binding specs
	int gap_inner;	  // spacing between tiled windows
	int gap_outer;	  // spacing between tiles and usable-area edges
	bool smart_gaps;  // remove outer gaps for one tiled window
	int master_percent;
	bool anim_enabled; // master switch; false = every animation instant
	bool anim_workspace_enabled; // per-animation switch for the workspace
				     // slide
	int anim_workspace_ms; // workspace-switch slide duration, 0 = instant
	enum sweets_anim_direction anim_workspace_direction; // slide axis
	struct sweets_bezier anim_workspace_curve; // slide easing curve
	bool anim_window_open_enabled; // per-animation switch for window open
	enum sweets_anim_window_open_type anim_window_open_type;
	float anim_window_open_initial_scale; // zoom start ratio
	int anim_window_open_ms; // window-open duration, 0 = instant
	struct sweets_bezier anim_window_open_curve; // window-open easing curve
	bool anim_window_move_enabled; // per-animation switch for move/resize
	int anim_window_move_ms; // tiled move/resize duration, 0 = instant
	struct sweets_bezier anim_window_move_curve; // move/resize easing curve
	bool anim_window_close_enabled; // per-animation switch for window close
	int anim_window_close_ms; // window-close fade duration, 0 = instant
	struct sweets_bezier
		anim_window_close_curve; // window-close easing curve
	float reorder_ratio;		 // drag-drop
	enum sweets_layout_kind
		default_layout; // layout new workspaces start in
	enum sweets_master_position
		default_master_position; // master side new workspaces start in
	enum sweets_layout_kind *layout_cycle; // owned ordered cycle set,
					       // NULL = full registry order
	size_t layout_cycle_len;	       // entries in layout_cycle

	float background[4];  // RGBA of the empty-desktop background color
	float special_dim[4]; // RGBA of the special workspace dimmer

	float notify_background[4]; // RGBA of the config-error bar background
	float notify_text[4];	    // RGBA of the config-error bar text
	float notify_accent[4]; // RGBA of the config-error bar accent stripe
	char *notify_font; // owned pango font description, NULL = bar default

	int border_width;   // window border thickness in pixels (0 = off)
	int border_radius;  // outer corner radius in logical pixels (0 = off)
	bool smart_borders; // drop the border for one lone tiled window
	float border_focused[4];   // RGBA of the focused window's border
	float border_unfocused[4]; // RGBA of unfocused windows' borders
	float border_urgent[4];	   // RGBA of an unfocused window demanding
				   // attention

	int tabbar_height;	   // tabbed-layout tab strip height (px)
	int tabbar_gap;		   // horizontal spacing between tabs (px)
	int tabbar_content_gap;	   // vertical gap between strip and window (px)
	char *tabbar_font;	   // owned pango font desc, NULL = default
	float tabbar_active_bg[4]; // RGBA of the active tab background
	float tabbar_active_fg[4]; // RGBA of the active tab title text
	float tabbar_inactive_bg[4]; // RGBA of inactive tab backgrounds
	float tabbar_inactive_fg[4]; // RGBA of inactive tab title text
	float tabbar_urgent_bg[4];   // RGBA of an urgent tab's background
	float tabbar_urgent_fg[4];   // RGBA of an urgent tab's title text

	bool keyboard_numlock;	   // lock the numpad on by default
	int keyboard_repeat_rate;  // key repeats per second (0 disables repeat)
	int keyboard_repeat_delay; // ms held before repeat begins
	char *keyboard_rules;	   // owned XKB rules name, NULL = XKB default
	char *keyboard_model;	   // owned XKB model name, NULL = XKB default
	char *keyboard_layout;	   // owned XKB layout name, NULL = XKB default
	char *keyboard_variant;	   // owned XKB variant name, NULL = XKB default
	char *keyboard_options;	   // owned XKB options, NULL = XKB default

	int cursor_size;    // xcursor size in logical pixels
	char *cursor_theme; // owned xcursor theme name, NULL = backend default

	bool pointer_follow_focus;
	bool pointer_follow_focus_restore; // restore last pointer spot vs
					   // center
	bool pointer_follow_workspace;
	bool pointer_follow_new_window;
	bool pointer_hide_when_following;
	struct sweets_input_config input;
	struct sweets_input_rule *input_rules;
	size_t input_rule_count;
	size_t input_rule_capacity;
	struct sweets_switch_binding *switch_bindings;
	size_t switch_binding_count;
	size_t switch_binding_capacity;

	bool focus_cross_monitor; // directional focus crosses into the next
				  // monitor when no in-workspace target exists
	bool move_cross_monitor; // directional window movement crosses into the
				 // next monitor at the edge

	bool drag_center_cursor; // a started move-drag recenters

	enum sweets_new_window new_window; // placement of newly mapped windows
	enum sweets_workspace_mode workspace_mode;
	bool workspace_move_follow; // follow a window moved to another
				    // workspace
	int workspace_limit; // usable workspaces (1..WORKSPACE_MAX); switch
			     // and move past this are ignored
	bool allow_tearing;  // permit tearing page-flips for fullscreen windows
			     // that request async presentation (VRR/gaming)
	bool explicit_sync; // advertise linux-drm-syncobj when the GPU supports
			    // it; off works around flaky driver page-flip
			    // timing

	struct sweets_keybinding *bindings;
	size_t binding_count;
	size_t binding_capacity;

	struct sweets_monitor_config *monitors;
	size_t monitor_count;
	size_t monitor_capacity;

	struct sweets_workspace_config *workspaces;
	size_t workspace_count;
	size_t workspace_capacity;

	struct sweets_env *envs;
	size_t env_count;
	size_t env_capacity;

	struct sweets_startup_command *startup_commands;
	size_t startup_command_count;
	size_t startup_command_capacity;
	struct sweets_view_rule *view_rules;
	size_t view_rule_count;
	size_t view_rule_capacity;

	char **sources;
	size_t source_count;
	size_t source_capacity;
};

struct sweets_config *sweets_config_default(void);

struct sweets_config *sweets_config_load(const char *path);

struct sweets_config *sweets_config_load_report(
	const char *path, struct sweets_config_error *error);

void sweets_config_destroy(struct sweets_config *config);

const char *sweets_config_system_path(void);

bool sweets_config_user_path(char *buf, size_t len);

// Add or replace a binding, taking ownership of its sequence and command
bool sweets_config_add_binding(
	struct sweets_config *config, struct sweets_keybinding binding);
bool sweets_config_add_switch_binding(
	struct sweets_config *config, struct sweets_switch_binding binding);

bool sweets_config_add_monitor(
	struct sweets_config *config, struct sweets_monitor_config monitor);

const struct sweets_monitor_config *sweets_config_find_monitor(
	const struct sweets_config *config, const char *name);

struct sweets_monitor_config *sweets_config_monitor_mut(
	struct sweets_config *config, const char *name);

// Validated field setters for runtime monitor changes; false rejects the value
bool sweets_monitor_config_set_scale(
	struct sweets_monitor_config *monitor, double scale);
bool sweets_monitor_refresh_from_hz(double hz, int *refresh_mhz);
bool sweets_monitor_config_set_mode(struct sweets_monitor_config *monitor,
	int width, int height, int refresh_mhz);
bool sweets_monitor_config_set_position(
	struct sweets_monitor_config *monitor, int x, int y);

bool sweets_monitor_config_set_transform(struct sweets_monitor_config *monitor,
	enum wl_output_transform transform);

bool sweets_monitor_config_set_enabled(
	struct sweets_monitor_config *monitor, bool enabled);
bool sweets_monitor_config_set_adaptive_sync(
	struct sweets_monitor_config *monitor, bool enabled);

bool sweets_transform_from_name(
	const char *name, enum wl_output_transform *transform);

// Output transform enum to its display name
const char *sweets_transform_name(enum wl_output_transform transform);

bool sweets_config_add_workspace(
	struct sweets_config *config, struct sweets_workspace_config workspace);

const char *sweets_config_workspace_monitor(
	const struct sweets_config *config, int index);

bool sweets_config_add_env(struct sweets_config *config, struct sweets_env env);

const struct sweets_env *sweets_config_find_env(
	const struct sweets_config *config, const char *name);

bool sweets_config_add_startup_command(
	struct sweets_config *config, struct sweets_startup_command command);

bool sweets_config_add_input_rule(
	struct sweets_config *config, struct sweets_input_rule rule);
bool sweets_config_add_view_rule(
	struct sweets_config *config, struct sweets_view_rule rule);

bool sweets_config_add_source(struct sweets_config *config, const char *path);

#endif
