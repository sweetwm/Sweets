#include "anim/easing.h"

static double clamp01(double t) {
	if (t < 0.0) {
		return 0.0;
	}
	if (t > 1.0) {
		return 1.0;
	}
	return t;
}

double sweets_ease_out_cubic(double t) {
	double inv = 1.0 - clamp01(t);
	return 1.0 - inv * inv * inv;
}
