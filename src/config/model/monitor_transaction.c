#include "config/monitor_transaction.h"

#include <stdlib.h>
#include <string.h>

static void monitor_store_finish(struct sweets_config *config) {
	for (size_t i = 0; i < config->monitor_count; i++) {
		free(config->monitors[i].name);
	}
	free(config->monitors);
	config->monitors = NULL;
	config->monitor_count = 0;
	config->monitor_capacity = 0;
}

bool sweets_monitor_transaction_init(
	struct sweets_monitor_transaction *transaction,
	struct sweets_config *target) {
	if (transaction == NULL || target == NULL) {
		return false;
	}
	*transaction = (struct sweets_monitor_transaction){
		.target = target,
		.staged = *target,
	};
	transaction->staged.monitors = NULL;
	transaction->staged.monitor_count = 0;
	transaction->staged.monitor_capacity = 0;

	for (size_t i = 0; i < target->monitor_count; i++) {
		struct sweets_monitor_config monitor = target->monitors[i];
		monitor.name = strdup(target->monitors[i].name);
		if (monitor.name == NULL ||
			!sweets_config_add_monitor(
				&transaction->staged, monitor)) {
			free(monitor.name);
			monitor_store_finish(&transaction->staged);
			return false;
		}
	}
	transaction->active = true;
	return true;
}

struct sweets_config *sweets_monitor_transaction_config(
	struct sweets_monitor_transaction *transaction) {
	return transaction != NULL && transaction->active ? &transaction->staged
							  : NULL;
}

void sweets_monitor_transaction_commit(
	struct sweets_monitor_transaction *transaction) {
	if (transaction == NULL || !transaction->active) {
		return;
	}
	monitor_store_finish(transaction->target);
	transaction->target->monitors = transaction->staged.monitors;
	transaction->target->monitor_count = transaction->staged.monitor_count;
	transaction->target->monitor_capacity =
		transaction->staged.monitor_capacity;
	transaction->staged.monitors = NULL;
	transaction->staged.monitor_count = 0;
	transaction->staged.monitor_capacity = 0;
	transaction->active = false;
}

void sweets_monitor_transaction_finish(
	struct sweets_monitor_transaction *transaction) {
	if (transaction == NULL || !transaction->active) {
		return;
	}
	monitor_store_finish(&transaction->staged);
	transaction->active = false;
}
