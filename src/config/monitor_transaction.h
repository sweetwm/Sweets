#ifndef SWEETS_CONFIG_MONITOR_TRANSACTION_H
#define SWEETS_CONFIG_MONITOR_TRANSACTION_H

#include <stdbool.h>

#include "config/config.h"

// Deep-copy the monitor section so runtime edits can be published atomically
struct sweets_monitor_transaction {
	struct sweets_config *target;
	struct sweets_config staged;
	bool active;
};

bool sweets_monitor_transaction_init(
	struct sweets_monitor_transaction *transaction,
	struct sweets_config *target);

struct sweets_config *sweets_monitor_transaction_config(
	struct sweets_monitor_transaction *transaction);

void sweets_monitor_transaction_commit(
	struct sweets_monitor_transaction *transaction);
void sweets_monitor_transaction_finish(
	struct sweets_monitor_transaction *transaction);

#endif
