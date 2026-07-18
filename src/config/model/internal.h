#ifndef SWEETS_CONFIG_INTERNAL_H
#define SWEETS_CONFIG_INTERNAL_H

#include <stdbool.h>

#include "config/config.h"

struct sweets_config *sweets_config_new_base(void);

bool sweets_config_add_emergency_bindings(struct sweets_config *config);

bool sweets_config_add_source_checked(struct sweets_config *config,
	const char *path, bool (*allocation_allowed)(void *data), void *data);

#endif
