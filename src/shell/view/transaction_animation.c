#include "shell/view/transaction_animation.h"

void sweets_txn_animation_reset(struct sweets_txn_animation *state) {
	*state = (struct sweets_txn_animation){0};
}

void sweets_txn_animation_begin(
	struct sweets_txn_animation *state, bool suppressed) {
	sweets_txn_animation_reset(state);
	state->current_suppressed = suppressed;
}

void sweets_txn_animation_merge_current(
	struct sweets_txn_animation *state, bool suppressed) {
	state->current_suppressed |= suppressed;
}

void sweets_txn_animation_queue_next(
	struct sweets_txn_animation *state, bool suppressed) {
	state->next_suppressed |= suppressed;
}

void sweets_txn_animation_advance(struct sweets_txn_animation *state) {
	state->current_suppressed = state->next_suppressed;
	state->next_suppressed = false;
}
