#include <assert.h>
#include <math.h>
#include <stdbool.h>

#include "anim/bezier.h"

static bool close_to(double a, double b) {
	return fabs(a - b) < 1e-3;
}

int main(void) {
	// Endpoints are exact and progress is clamped
	struct sweets_bezier ease = {0.33, 1.0, 0.68, 1.0};
	assert(close_to(sweets_bezier_eval(&ease, 0.0), 0.0));
	assert(close_to(sweets_bezier_eval(&ease, 1.0), 1.0));
	assert(close_to(sweets_bezier_eval(&ease, -0.5), 0.0));
	assert(close_to(sweets_bezier_eval(&ease, 2.0), 1.0));

	// Linear curve maps x straight through to y
	struct sweets_bezier linear = {0.0, 0.0, 1.0, 1.0};
	assert(close_to(sweets_bezier_eval(&linear, 0.25), 0.25));
	assert(close_to(sweets_bezier_eval(&linear, 0.5), 0.5));
	assert(close_to(sweets_bezier_eval(&linear, 0.9), 0.9));

	// An ease-out curve is ahead of linear in the first half
	assert(sweets_bezier_eval(&ease, 0.5) > 0.5);

	// Overshooting control points push y past 1 before settling back
	struct sweets_bezier overshoot = {0.34, 1.56, 0.64, 1.0};
	double peak = 0.0;
	for (int i = 0; i <= 50; i++) {
		double y = sweets_bezier_eval(&overshoot, i / 50.0);
		if (y > peak) {
			peak = y;
		}
	}
	assert(peak > 1.0);
	assert(close_to(sweets_bezier_eval(&overshoot, 1.0), 1.0));

	// Output rises monotonically in x for a plain ease curve
	double prev = -1.0;
	for (int i = 0; i <= 20; i++) {
		double y = sweets_bezier_eval(&ease, i / 20.0);
		assert(y >= prev - 1e-6);
		prev = y;
	}

	return 0;
}
