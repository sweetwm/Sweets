#ifndef SWEETS_TIMING_H
#define SWEETS_TIMING_H

#include <time.h>

// Lightweight monotonic stopwatch for instrumenting startup and operations
static inline void sweets_timer_start(struct timespec *timer) {
	clock_gettime(CLOCK_MONOTONIC, timer);
}

static inline double sweets_timer_elapsed_ms(const struct timespec *timer) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return (double)(now.tv_sec - timer->tv_sec) * 1000.0 +
	       (double)(now.tv_nsec - timer->tv_nsec) / 1.0e6;
}

#endif
