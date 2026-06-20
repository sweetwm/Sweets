#include "diagnostics/output_commit.h"

#include <string.h>

#define SWEETS_OUTPUT_COMMIT_REPORT_INTERVAL_US INT64_C(1000000)
#define SWEETS_OUTPUT_COMMIT_RECOVERY_FAILURES 2U

static int64_t elapsed_us(
	const struct timespec *start, const struct timespec *end) {
	return (int64_t)(end->tv_sec - start->tv_sec) * INT64_C(1000000) +
	       (end->tv_nsec - start->tv_nsec) / 1000;
}

static bool report_and_reset(
	struct sweets_output_commit_diagnostics *diagnostics,
	const struct timespec *now, bool recovered,
	struct sweets_output_commit_report *report) {
	*report = (struct sweets_output_commit_report){
		.frame_count = diagnostics->frame_count,
		.failure_count = diagnostics->failure_count,
		.duration_us = elapsed_us(&diagnostics->started_at, now),
		.recovered = recovered,
	};
	memset(diagnostics, 0, sizeof(*diagnostics));
	return true;
}

bool sweets_output_commit_record(
	struct sweets_output_commit_diagnostics *diagnostics, bool committed,
	const struct timespec *now,
	struct sweets_output_commit_report *report) {
	*report = (struct sweets_output_commit_report){0};
	if (!diagnostics->active) {
		if (committed) {
			return false;
		}
		diagnostics->active = true;
		diagnostics->started_at = *now;
	}

	diagnostics->frame_count++;
	if (!committed) {
		diagnostics->failure_count++;
	}

	if (committed) {
		if (diagnostics->failure_count >=
			SWEETS_OUTPUT_COMMIT_RECOVERY_FAILURES) {
			return report_and_reset(diagnostics, now, true, report);
		}
		memset(diagnostics, 0, sizeof(*diagnostics));
		return false;
	}
	if (elapsed_us(&diagnostics->started_at, now) >=
		SWEETS_OUTPUT_COMMIT_REPORT_INTERVAL_US) {
		return report_and_reset(diagnostics, now, false, report);
	}
	return false;
}
