#ifndef SWEETS_OUTPUT_COMMIT_H
#define SWEETS_OUTPUT_COMMIT_H

#include <stdbool.h>
#include <stdint.h>
#include <time.h>

struct sweets_output_commit_diagnostics {
	struct timespec started_at;
	uint64_t frame_count;
	uint64_t failure_count;
	bool active;
};

struct sweets_output_commit_report {
	uint64_t frame_count;
	uint64_t failure_count;
	int64_t duration_us;
	bool recovered;
};

// Record a scene commit and return a periodic failure or recovery summary
bool sweets_output_commit_record(
	struct sweets_output_commit_diagnostics *diagnostics, bool committed,
	const struct timespec *now, struct sweets_output_commit_report *report);

#endif
