#include <stdlib.h>
#include <string.h>

#include <wlr/util/log.h>

#include "config/config.h"

static void env_finish(struct sweets_env *env) {
	free(env->name);
	free(env->value);
	env->name = NULL;
	env->value = NULL;
}

bool sweets_config_add_env(
	struct sweets_config *config, struct sweets_env env) {
	for (size_t i = 0; i < config->env_count; i++) {
		struct sweets_env *existing = &config->envs[i];
		if (strcmp(existing->name, env.name) == 0) {
			env_finish(existing);
			*existing = env;
			return true;
		}
	}

	if (config->env_count == config->env_capacity) {
		size_t cap =
			config->env_capacity ? config->env_capacity * 2 : 16;
		struct sweets_env *grown =
			realloc(config->envs, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->envs = grown;
		config->env_capacity = cap;
	}
	config->envs[config->env_count++] = env;
	return true;
}

const struct sweets_env *sweets_config_find_env(
	const struct sweets_config *config, const char *name) {
	for (size_t i = 0; i < config->env_count; i++) {
		if (strcmp(config->envs[i].name, name) == 0) {
			return &config->envs[i];
		}
	}
	return NULL;
}

bool sweets_config_apply_env(const struct sweets_config *config) {
	for (size_t i = 0; i < config->env_count; i++) {
		const struct sweets_env *env = &config->envs[i];
		if (setenv(env->name, env->value, true) != 0) {
			wlr_log(WLR_ERROR, "failed to set env %s", env->name);
			return false;
		}
	}
	return true;
}
