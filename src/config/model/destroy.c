#include <stdlib.h>

#include "config/config.h"

static void binding_finish(struct sweets_keybinding *binding) {
	free(binding->sequence);
	free(binding->spawn_command);
}

static void env_finish(struct sweets_env *env) {
	free(env->name);
	free(env->value);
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
		free(config->startup_commands[i].command);
	}
	for (size_t i = 0; i < config->input_rule_count; i++) {
		free(config->input_rules[i].name);
	}
	for (size_t i = 0; i < config->switch_binding_count; i++) {
		free(config->switch_bindings[i].command);
	}
	for (size_t i = 0; i < config->view_rule_count; i++) {
		free(config->view_rules[i].app_id);
		free(config->view_rules[i].title);
		free(config->view_rules[i].monitor);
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
