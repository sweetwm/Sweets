#ifndef SWEETS_OUTPUT_TRANSACTION_H
#define SWEETS_OUTPUT_TRANSACTION_H

#include <stdbool.h>

enum sweets_output_transaction_step {
	SWEETS_OUTPUT_STEP_ALLOCATE,
	SWEETS_OUTPUT_STEP_LAYOUT,
	SWEETS_OUTPUT_STEP_SCENE,
	SWEETS_OUTPUT_STEP_SESSION_LOCK,
	SWEETS_OUTPUT_STEP_WORKSPACES,
	SWEETS_OUTPUT_STEP_CONFIGURE,
	SWEETS_OUTPUT_STEP_COUNT,
};

struct sweets_output_transaction_ops {
	bool (*create)(void *data, enum sweets_output_transaction_step step);
	void (*destroy)(void *data, enum sweets_output_transaction_step step);
	void (*publish)(void *data);
};

bool sweets_output_transaction_execute(
	const struct sweets_output_transaction_ops *ops, void *data);

#endif
