#ifndef SWEETS_TRANSACTION_ANIMATION_H
#define SWEETS_TRANSACTION_ANIMATION_H

#include <stdbool.h>

struct sweets_txn_animation {
	bool stage_suppressed;	 // synchronous arrange request
	bool current_suppressed; // active transaction round
	bool next_suppressed;	 // target queued behind the round
};

void sweets_txn_animation_reset(struct sweets_txn_animation *state);
void sweets_txn_animation_begin(
	struct sweets_txn_animation *state, bool suppressed);
void sweets_txn_animation_merge_current(
	struct sweets_txn_animation *state, bool suppressed);
void sweets_txn_animation_queue_next(
	struct sweets_txn_animation *state, bool suppressed);
void sweets_txn_animation_advance(struct sweets_txn_animation *state);

#endif
