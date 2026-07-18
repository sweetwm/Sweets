#include "config/environment.h"

#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include <wlr/util/log.h>

#include "config/config.h"

struct sweets_env_snapshot {
	char *name;
	char *value;
	bool touched;
};

static struct sweets_env_snapshot *snapshot_find(
	struct sweets_env_transaction *transaction, const char *name) {
	for (size_t i = 0; i < transaction->snapshot_count; i++) {
		if (strcmp(transaction->snapshots[i].name, name) == 0) {
			return &transaction->snapshots[i];
		}
	}
	return NULL;
}

static bool snapshot_add(
	struct sweets_env_transaction *transaction, const char *name) {
	if (snapshot_find(transaction, name) != NULL) {
		return true;
	}

	struct sweets_env_snapshot *snapshot =
		&transaction->snapshots[transaction->snapshot_count];
	snapshot->name = strdup(name);
	if (snapshot->name == NULL) {
		return false;
	}
	const char *value = getenv(name);
	if (value != NULL) {
		snapshot->value = strdup(value);
		if (snapshot->value == NULL) {
			free(snapshot->name);
			snapshot->name = NULL;
			return false;
		}
	}
	transaction->snapshot_count++;
	return true;
}

static bool snapshot_all(struct sweets_env_transaction *transaction,
	const struct sweets_config *current, const struct sweets_config *next) {
	size_t current_count = current != NULL ? current->env_count : 0;
	if (current_count > SIZE_MAX - next->env_count) {
		return false;
	}
	size_t capacity = current_count + next->env_count;
	if (capacity > 0) {
		transaction->snapshots =
			calloc(capacity, sizeof(*transaction->snapshots));
		if (transaction->snapshots == NULL) {
			return false;
		}
	}

	for (size_t i = 0; i < next->env_count; i++) {
		if (!snapshot_add(transaction, next->envs[i].name)) {
			return false;
		}
	}
	for (size_t i = 0; i < current_count; i++) {
		if (!snapshot_add(transaction, current->envs[i].name)) {
			return false;
		}
	}
	return true;
}

bool sweets_env_transaction_rollback(
	struct sweets_env_transaction *transaction) {
	bool restored = true;
	for (size_t i = transaction->snapshot_count; i > 0; i--) {
		struct sweets_env_snapshot *snapshot =
			&transaction->snapshots[i - 1];
		if (!snapshot->touched) {
			continue;
		}
		int result =
			snapshot->value != NULL
				? setenv(snapshot->name, snapshot->value, true)
				: unsetenv(snapshot->name);
		if (result != 0) {
			wlr_log(WLR_ERROR, "failed to restore env %s: %s",
				snapshot->name, strerror(errno));
			restored = false;
			continue;
		}
		snapshot->touched = false;
	}
	transaction->active = !restored;
	return restored;
}

static bool apply_next(struct sweets_env_transaction *transaction,
	const struct sweets_config *next) {
	for (size_t i = 0; i < next->env_count; i++) {
		const struct sweets_env *env = &next->envs[i];
		struct sweets_env_snapshot *snapshot =
			snapshot_find(transaction, env->name);
		if (snapshot == NULL) {
			return false;
		}
		if (setenv(env->name, env->value, true) != 0) {
			wlr_log(WLR_ERROR, "failed to set env %s: %s",
				env->name, strerror(errno));
			return false;
		}
		snapshot->touched = true;
		transaction->active = true;
	}
	return true;
}

static bool unset_removed(struct sweets_env_transaction *transaction,
	const struct sweets_config *current, const struct sweets_config *next) {
	if (current == NULL) {
		return true;
	}
	for (size_t i = 0; i < current->env_count; i++) {
		const char *name = current->envs[i].name;
		if (sweets_config_find_env(next, name) != NULL) {
			continue;
		}
		struct sweets_env_snapshot *snapshot =
			snapshot_find(transaction, name);
		if (snapshot == NULL) {
			return false;
		}
		if (unsetenv(name) != 0) {
			wlr_log(WLR_ERROR, "failed to unset env %s: %s", name,
				strerror(errno));
			return false;
		}
		snapshot->touched = true;
		transaction->active = true;
	}
	return true;
}

bool sweets_env_transaction_start(struct sweets_env_transaction *transaction,
	const struct sweets_config *current, const struct sweets_config *next) {
	*transaction = (struct sweets_env_transaction){0};
	if (next == NULL) {
		wlr_log(WLR_ERROR, "cannot apply a null environment config");
		return false;
	}
	if (!snapshot_all(transaction, current, next)) {
		wlr_log(WLR_ERROR, "failed to snapshot configured environment");
		return false;
	}
	if (apply_next(transaction, next) &&
		unset_removed(transaction, current, next)) {
		return true;
	}
	if (!sweets_env_transaction_rollback(transaction)) {
		wlr_log(WLR_ERROR,
			"configured environment rollback incomplete");
	}
	return false;
}

void sweets_env_transaction_commit(struct sweets_env_transaction *transaction) {
	transaction->active = false;
}

void sweets_env_transaction_finish(struct sweets_env_transaction *transaction) {
	if (transaction->active &&
		!sweets_env_transaction_rollback(transaction)) {
		wlr_log(WLR_ERROR,
			"configured environment rollback incomplete");
	}
	for (size_t i = 0; i < transaction->snapshot_count; i++) {
		free(transaction->snapshots[i].name);
		free(transaction->snapshots[i].value);
	}
	free(transaction->snapshots);
	*transaction = (struct sweets_env_transaction){0};
}

bool sweets_env_apply_initial(const struct sweets_config *config) {
	struct sweets_env_transaction transaction = {0};
	bool applied = sweets_env_transaction_start(&transaction, NULL, config);
	if (applied) {
		sweets_env_transaction_commit(&transaction);
	}
	sweets_env_transaction_finish(&transaction);
	return applied;
}
