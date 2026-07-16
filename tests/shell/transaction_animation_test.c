#include <assert.h>

#include "shell/view/transaction_animation.h"

int main(void) {
	struct sweets_txn_animation state = {0};

	sweets_txn_animation_begin(&state, false);
	assert(!state.current_suppressed);
	sweets_txn_animation_merge_current(&state, true);
	assert(state.current_suppressed);

	sweets_txn_animation_queue_next(&state, false);
	sweets_txn_animation_queue_next(&state, true);
	assert(state.next_suppressed);
	sweets_txn_animation_advance(&state);
	assert(state.current_suppressed);
	assert(!state.next_suppressed);

	state.stage_suppressed = true;
	sweets_txn_animation_reset(&state);
	assert(!state.stage_suppressed);
	assert(!state.current_suppressed);
	return 0;
}
