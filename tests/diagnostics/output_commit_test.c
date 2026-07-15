#include <assert.h>
#include <stdbool.h>

#include "diagnostics/output_commit.h"

static struct timespec at_us(long us) {
	return (struct timespec){
		.tv_sec = us / 1000000,
		.tv_nsec = (us % 1000000) * 1000,
	};
}

static void test_reports_recovery(void) {
	struct sweets_output_commit_diagnostics diagnostics = {0};
	struct sweets_output_commit_report report;
	struct timespec now = at_us(0);
	assert(!sweets_output_commit_record(
		&diagnostics, false, &now, &report));
	now = at_us(16000);
	assert(!sweets_output_commit_record(
		&diagnostics, false, &now, &report));
	now = at_us(33000);
	assert(sweets_output_commit_record(&diagnostics, true, &now, &report));
	assert(report.recovered);
	assert(report.failure_count == 2);
	assert(report.frame_count == 3);
	assert(report.duration_us == 33000);
}

static void test_rate_limits_continued_failures(void) {
	struct sweets_output_commit_diagnostics diagnostics = {0};
	struct sweets_output_commit_report report;
	struct timespec now = at_us(0);
	assert(!sweets_output_commit_record(
		&diagnostics, false, &now, &report));
	now = at_us(999000);
	assert(!sweets_output_commit_record(
		&diagnostics, false, &now, &report));
	now = at_us(1000000);
	assert(sweets_output_commit_record(&diagnostics, false, &now, &report));
	assert(!report.recovered);
	assert(report.failure_count == 3);
	assert(report.frame_count == 3);
	assert(report.duration_us == 1000000);
}

static void test_skips_single_failure_recovery(void) {
	struct sweets_output_commit_diagnostics diagnostics = {0};
	struct sweets_output_commit_report report;
	struct timespec now = at_us(0);
	assert(!sweets_output_commit_record(
		&diagnostics, false, &now, &report));
	now = at_us(500);
	assert(!sweets_output_commit_record(&diagnostics, true, &now, &report));
}

static void test_ignores_successes_without_failures(void) {
	struct sweets_output_commit_diagnostics diagnostics = {0};
	struct sweets_output_commit_report report;
	struct timespec now = at_us(0);
	assert(!sweets_output_commit_record(&diagnostics, true, &now, &report));
	now = at_us(16000);
	assert(!sweets_output_commit_record(&diagnostics, true, &now, &report));
}

int main(void) {
	test_reports_recovery();
	test_rate_limits_continued_failures();
	test_skips_single_failure_recovery();
	test_ignores_successes_without_failures();
	return 0;
}
