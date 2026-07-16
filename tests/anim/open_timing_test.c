#include <assert.h>
#include <math.h>
#include <stdbool.h>

#include "anim/view/open_timing.h"

static bool close_enough(double a, double b) {
	return fabs(a - b) < 0.000001;
}

static void test_slow_open_keeps_its_own_clock(void) {
	double at_move_settle = sweets_anim_open_effect_progress(250.0, 900.0);
	double next_frame = sweets_anim_open_effect_progress(266.0, 900.0);
	assert(close_enough(at_move_settle, 250.0 / 900.0));
	assert(next_frame > at_move_settle);
	assert(next_frame < 1.0);
}

static void test_progress_bounds(void) {
	assert(sweets_anim_open_effect_progress(-1.0, 900.0) == 0.0);
	assert(sweets_anim_open_effect_progress(900.0, 900.0) == 1.0);
	assert(sweets_anim_open_effect_progress(1000.0, 900.0) == 1.0);
	assert(sweets_anim_open_effect_progress(0.0, 0.0) == 1.0);
}

int main(void) {
	test_slow_open_keeps_its_own_clock();
	test_progress_bounds();
	return 0;
}
