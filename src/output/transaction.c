#include "output/transaction.h"

#include <stddef.h>

bool sweets_output_transaction_execute(
	const struct sweets_output_transaction_ops *ops, void *data) {
	if (ops == NULL || ops->create == NULL || ops->destroy == NULL ||
		ops->publish == NULL) {
		return false;
	}

	enum sweets_output_transaction_step step = SWEETS_OUTPUT_STEP_ALLOCATE;
	for (; step < SWEETS_OUTPUT_STEP_COUNT; step++) {
		if (!ops->create(data, step)) {
			while (step > SWEETS_OUTPUT_STEP_ALLOCATE) {
				step--;
				ops->destroy(data, step);
			}
			return false;
		}
	}

	ops->publish(data);
	return true;
}
