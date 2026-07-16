#ifndef SWEETS_TRANSACTION_PACING_H
#define SWEETS_TRANSACTION_PACING_H

#include <stdbool.h>

struct sweets_output;
struct sweets_compositor;

// Pace configured surfaces hidden behind transaction snapshots
bool sweets_txn_pace_output(struct sweets_output *output);

bool sweets_txn_round_ready(struct sweets_compositor *compositor);

bool sweets_txn_resize_origin_merge(
	bool prior_interactive_resize, bool interactive_resize);

// Interactive resize follows Sway's latency-first timeout policy
bool sweets_txn_release_resize_snapshot(
	bool content_ready, bool interactive_resize);

#endif
