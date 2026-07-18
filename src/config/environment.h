#ifndef SWEETS_CONFIG_ENVIRONMENT_H
#define SWEETS_CONFIG_ENVIRONMENT_H

#include <stdbool.h>
#include <stddef.h>

struct sweets_config;
struct sweets_env_snapshot;

struct sweets_env_transaction {
	struct sweets_env_snapshot *snapshots;
	size_t snapshot_count;
	bool active;
};

bool sweets_env_transaction_start(struct sweets_env_transaction *transaction,
	const struct sweets_config *current, const struct sweets_config *next);

bool sweets_env_transaction_rollback(
	struct sweets_env_transaction *transaction);

void sweets_env_transaction_commit(struct sweets_env_transaction *transaction);

// Rolls back an active transaction before releasing its snapshots
void sweets_env_transaction_finish(struct sweets_env_transaction *transaction);

bool sweets_env_apply_initial(const struct sweets_config *config);

#endif
