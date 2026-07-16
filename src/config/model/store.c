#include <stdlib.h>
#include <string.h>

#include <wlr/types/wlr_keyboard.h>

#include "config/config.h"
#include "config/model/internal.h"

#define SWEETS_DEFAULT_GAP_INNER 8
#define SWEETS_DEFAULT_GAP_OUTER 8
#define SWEETS_DEFAULT_MASTER 50
#define SWEETS_DEFAULT_ANIM_WORKSPACE_MS 220
#define SWEETS_DEFAULT_ANIM_WINDOW_OPEN_MS 200
#define SWEETS_DEFAULT_ANIM_WINDOW_OPEN_SCALE 0.8f
#define SWEETS_DEFAULT_ANIM_WINDOW_MOVE_MS 250
#define SWEETS_DEFAULT_ANIM_WINDOW_CLOSE_MS 200
#define SWEETS_DEFAULT_ANIM_CURVE ((struct sweets_bezier){0.33, 1.0, 0.68, 1.0})
#define SWEETS_DEFAULT_BORDER 2
#define SWEETS_DEFAULT_TABBAR_HEIGHT 24
#define SWEETS_DEFAULT_TABBAR_GAP 4
#define SWEETS_DEFAULT_TABBAR_CONTENT_GAP 8
#define SWEETS_DEFAULT_REORDER_RATIO 0.1f
#define SWEETS_DEFAULT_CURSOR_SIZE 24
#define SWEETS_DEFAULT_REPEAT_RATE 25
#define SWEETS_DEFAULT_REPEAT_DELAY 600

static const float default_border_focused[4] = {0.761f, 0.478f, 1.0f, 1.0f};
static const float default_border_unfocused[4] = {0.20f, 0.20f, 0.22f, 1.0f};
// #f7768e: a warm red so an attention-seeking window stands out
static const float default_border_urgent[4] = {0.969f, 0.463f, 0.557f, 1.0f};

static const float default_tabbar_active_bg[4] = {0.761f, 0.478f, 1.0f, 1.0f};
static const float default_tabbar_active_fg[4] = {1.0f, 1.0f, 1.0f, 1.0f};
static const float default_tabbar_inactive_bg[4] = {0.13f, 0.13f, 0.16f, 1.0f};
static const float default_tabbar_inactive_fg[4] = {0.72f, 0.72f, 0.76f, 1.0f};
// #f7768e: the same warm red as an urgent border so the tab stands out
static const float default_tabbar_urgent_bg[4] = {0.969f, 0.463f, 0.557f, 1.0f};
static const float default_tabbar_urgent_fg[4] = {1.0f, 1.0f, 1.0f, 1.0f};

// #12121c
static const float default_background[4] = {
	0.070588f, 0.070588f, 0.109804f, 1.0f};

// #000000a6
static const float default_special_dim[4] = {0.0f, 0.0f, 0.0f, 0.65098f};

// Config-error bar palette: dark red ground, bright red stripe, white text
static const float default_notify_background[4] = {0.42f, 0.07f, 0.07f, 1.0f};
static const float default_notify_text[4] = {1.0f, 1.0f, 1.0f, 1.0f};
static const float default_notify_accent[4] = {0.93f, 0.27f, 0.27f, 1.0f};

struct sweets_config *sweets_config_new_base(void) {
	struct sweets_config *config = calloc(1, sizeof(*config));
	if (config == NULL) {
		return NULL;
	}
	config->mod_key = WLR_MODIFIER_LOGO;
	config->gap_inner = SWEETS_DEFAULT_GAP_INNER;
	config->gap_outer = SWEETS_DEFAULT_GAP_OUTER;
	config->smart_gaps = false;
	config->master_percent = SWEETS_DEFAULT_MASTER;
	config->anim_enabled = true;
	config->anim_workspace_enabled = true;
	config->anim_workspace_ms = SWEETS_DEFAULT_ANIM_WORKSPACE_MS;
	config->anim_workspace_direction = SWEETS_ANIM_DIR_AUTO;
	config->anim_workspace_curve = SWEETS_DEFAULT_ANIM_CURVE;
	config->anim_window_open_enabled = true;
	config->anim_window_open_type = SWEETS_ANIM_WINDOW_OPEN_FADE;
	config->anim_window_open_initial_scale =
		SWEETS_DEFAULT_ANIM_WINDOW_OPEN_SCALE;
	config->anim_window_open_ms = SWEETS_DEFAULT_ANIM_WINDOW_OPEN_MS;
	config->anim_window_open_curve = SWEETS_DEFAULT_ANIM_CURVE;
	config->anim_window_move_enabled = true;
	config->anim_window_move_ms = SWEETS_DEFAULT_ANIM_WINDOW_MOVE_MS;
	config->anim_window_move_curve = SWEETS_DEFAULT_ANIM_CURVE;
	config->anim_window_close_enabled = true;
	config->anim_window_close_ms = SWEETS_DEFAULT_ANIM_WINDOW_CLOSE_MS;
	config->anim_window_close_curve = SWEETS_DEFAULT_ANIM_CURVE;
	config->reorder_ratio = SWEETS_DEFAULT_REORDER_RATIO;
	config->default_layout = SWEETS_LAYOUT_TILE;
	config->default_master_position = SWEETS_MASTER_LEFT;
	config->layout_cycle = NULL; // NULL = cycle the full registry order
	config->layout_cycle_len = 0;
	config->border_width = SWEETS_DEFAULT_BORDER;
	config->smart_borders = false;
	memcpy(config->border_focused, default_border_focused,
		sizeof(config->border_focused));
	memcpy(config->border_unfocused, default_border_unfocused,
		sizeof(config->border_unfocused));
	memcpy(config->border_urgent, default_border_urgent,
		sizeof(config->border_urgent));
	config->tabbar_height = SWEETS_DEFAULT_TABBAR_HEIGHT;
	config->tabbar_gap = SWEETS_DEFAULT_TABBAR_GAP;
	config->tabbar_content_gap = SWEETS_DEFAULT_TABBAR_CONTENT_GAP;
	config->tabbar_font = NULL;
	memcpy(config->tabbar_active_bg, default_tabbar_active_bg,
		sizeof(config->tabbar_active_bg));
	memcpy(config->tabbar_active_fg, default_tabbar_active_fg,
		sizeof(config->tabbar_active_fg));
	memcpy(config->tabbar_inactive_bg, default_tabbar_inactive_bg,
		sizeof(config->tabbar_inactive_bg));
	memcpy(config->tabbar_inactive_fg, default_tabbar_inactive_fg,
		sizeof(config->tabbar_inactive_fg));
	memcpy(config->tabbar_urgent_bg, default_tabbar_urgent_bg,
		sizeof(config->tabbar_urgent_bg));
	memcpy(config->tabbar_urgent_fg, default_tabbar_urgent_fg,
		sizeof(config->tabbar_urgent_fg));
	memcpy(config->background, default_background,
		sizeof(config->background));
	memcpy(config->special_dim, default_special_dim,
		sizeof(config->special_dim));
	memcpy(config->notify_background, default_notify_background,
		sizeof(config->notify_background));
	memcpy(config->notify_text, default_notify_text,
		sizeof(config->notify_text));
	memcpy(config->notify_accent, default_notify_accent,
		sizeof(config->notify_accent));
	config->notify_font = NULL;
	config->keyboard_numlock = true;
	config->keyboard_repeat_rate = SWEETS_DEFAULT_REPEAT_RATE;
	config->keyboard_repeat_delay = SWEETS_DEFAULT_REPEAT_DELAY;
	config->cursor_size = SWEETS_DEFAULT_CURSOR_SIZE;
	config->cursor_theme = NULL;
	config->pointer_follow_focus = true;
	config->pointer_follow_focus_restore = true;
	config->pointer_follow_workspace = true;
	config->pointer_follow_new_window = true;
	config->pointer_hide_when_following = false;
	config->focus_cross_monitor = true;
	config->move_cross_monitor = true;
	config->drag_center_cursor = true;
	config->new_window = SWEETS_NEW_WINDOW_MASTER;
	config->workspace_mode = SWEETS_WORKSPACE_SHARED;
	config->workspace_move_follow = false;
	config->workspace_limit = SWEETS_CONFIG_WORKSPACE_MAX;
	config->allow_tearing = false;
	config->explicit_sync = true;
	return config;
}

static void binding_finish(struct sweets_keybinding *binding) {
	free(binding->sequence);
	binding->sequence = NULL;
	binding->sequence_length = 0;
	free(binding->spawn_command);
	binding->spawn_command = NULL;
}

static bool sequence_matches(const struct sweets_keybinding *left,
	const struct sweets_keybinding *right, size_t length) {
	return memcmp(left->sequence, right->sequence,
		       length * sizeof(*left->sequence)) == 0;
}

static void env_finish(struct sweets_env *env) {
	free(env->name);
	free(env->value);
	env->name = NULL;
	env->value = NULL;
}

static void startup_command_finish(struct sweets_startup_command *command) {
	free(command->command);
	command->command = NULL;
}

static void input_rule_finish(struct sweets_input_rule *rule) {
	free(rule->name);
	rule->name = NULL;
}

static void switch_binding_finish(struct sweets_switch_binding *binding) {
	free(binding->command);
	binding->command = NULL;
}
static void view_rule_finish(struct sweets_view_rule *rule) {
	free(rule->app_id);
	free(rule->title);
	free(rule->monitor);
}

bool sweets_config_add_binding(
	struct sweets_config *config, struct sweets_keybinding binding) {
	if (binding.sequence == NULL || binding.sequence_length == 0) {
		return false;
	}
	for (size_t i = 0; i < config->binding_count; i++) {
		struct sweets_keybinding *existing = &config->bindings[i];
		size_t shared =
			existing->sequence_length < binding.sequence_length
				? existing->sequence_length
				: binding.sequence_length;
		if (!sequence_matches(existing, &binding, shared)) {
			continue;
		}
		if (existing->sequence_length == binding.sequence_length) {
			binding_finish(existing);
			*existing = binding;
			return true;
		}
		return false;
	}

	if (config->binding_count == config->binding_capacity) {
		size_t cap = config->binding_capacity
				     ? config->binding_capacity * 2
				     : 16;
		struct sweets_keybinding *grown =
			realloc(config->bindings, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->bindings = grown;
		config->binding_capacity = cap;
	}
	config->bindings[config->binding_count++] = binding;
	return true;
}

void sweets_config_destroy(struct sweets_config *config) {
	if (config == NULL) {
		return;
	}
	for (size_t i = 0; i < config->binding_count; i++) {
		binding_finish(&config->bindings[i]);
	}
	for (size_t i = 0; i < config->monitor_count; i++) {
		free(config->monitors[i].name);
	}
	for (size_t i = 0; i < config->workspace_count; i++) {
		free(config->workspaces[i].monitor_name);
	}
	for (size_t i = 0; i < config->env_count; i++) {
		env_finish(&config->envs[i]);
	}
	for (size_t i = 0; i < config->startup_command_count; i++) {
		startup_command_finish(&config->startup_commands[i]);
	}
	for (size_t i = 0; i < config->input_rule_count; i++) {
		input_rule_finish(&config->input_rules[i]);
	}
	for (size_t i = 0; i < config->switch_binding_count; i++) {
		switch_binding_finish(&config->switch_bindings[i]);
	}
	for (size_t i = 0; i < config->view_rule_count; i++) {
		view_rule_finish(&config->view_rules[i]);
	}
	for (size_t i = 0; i < config->source_count; i++) {
		free(config->sources[i]);
	}
	free((void *)config->sources);
	free(config->layout_cycle);
	free(config->cursor_theme);
	free(config->notify_font);
	free(config->tabbar_font);
	free(config->keyboard_rules);
	free(config->keyboard_model);
	free(config->keyboard_layout);
	free(config->keyboard_variant);
	free(config->keyboard_options);
	free(config->bindings);
	free(config->monitors);
	free(config->workspaces);
	free(config->envs);
	free(config->startup_commands);
	free(config->input_rules);
	free(config->switch_bindings);
	free(config->view_rules);
	free(config);
}

bool sweets_config_add_startup_command(
	struct sweets_config *config, struct sweets_startup_command command) {
	if (config->startup_command_count == config->startup_command_capacity) {
		size_t capacity = config->startup_command_capacity
					  ? config->startup_command_capacity * 2
					  : 4;
		struct sweets_startup_command *grown = realloc(
			config->startup_commands, capacity * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->startup_commands = grown;
		config->startup_command_capacity = capacity;
	}
	config->startup_commands[config->startup_command_count++] = command;
	return true;
}

bool sweets_config_add_switch_binding(
	struct sweets_config *config, struct sweets_switch_binding binding) {
	if (config->switch_binding_count == config->switch_binding_capacity) {
		size_t cap = config->switch_binding_capacity
				     ? config->switch_binding_capacity * 2
				     : 4;
		struct sweets_switch_binding *grown =
			realloc(config->switch_bindings, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->switch_bindings = grown;
		config->switch_binding_capacity = cap;
	}
	config->switch_bindings[config->switch_binding_count++] = binding;
	return true;
}

bool sweets_config_add_input_rule(
	struct sweets_config *config, struct sweets_input_rule rule) {
	if (config->input_rule_count == config->input_rule_capacity) {
		size_t cap = config->input_rule_capacity
				     ? config->input_rule_capacity * 2
				     : 4;
		struct sweets_input_rule *grown =
			realloc(config->input_rules, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->input_rules = grown;
		config->input_rule_capacity = cap;
	}
	config->input_rules[config->input_rule_count++] = rule;
	return true;
}

bool sweets_config_add_source(struct sweets_config *config, const char *path) {
	for (size_t i = 0; i < config->source_count; i++) {
		if (strcmp(config->sources[i], path) == 0) {
			return true;
		}
	}
	if (config->source_count == config->source_capacity) {
		size_t cap = config->source_capacity
				     ? config->source_capacity * 2
				     : 4;
		char **grown = (char **)realloc(
			(void *)config->sources, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->sources = grown;
		config->source_capacity = cap;
	}
	char *copy = strdup(path);
	if (copy == NULL) {
		return false;
	}
	config->sources[config->source_count++] = copy;
	return true;
}

bool sweets_config_add_view_rule(
	struct sweets_config *config, struct sweets_view_rule rule) {
	if (config->view_rule_count == config->view_rule_capacity) {
		size_t cap = config->view_rule_capacity
				     ? config->view_rule_capacity * 2
				     : 4;
		struct sweets_view_rule *grown =
			realloc(config->view_rules, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->view_rules = grown;
		config->view_rule_capacity = cap;
	}
	config->view_rules[config->view_rule_count++] = rule;
	return true;
}
