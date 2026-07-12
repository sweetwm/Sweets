#include "anim/bezier.h"

#include <math.h>

static double bezier_axis(double p1, double p2, double t) {
	double c = 3.0 * p1;
	double b = 3.0 * (p2 - p1) - c;
	double a = 1.0 - c - b;
	return ((a * t + b) * t + c) * t;
}

static double bezier_axis_slope(double p1, double p2, double t) {
	double c = 3.0 * p1;
	double b = 3.0 * (p2 - p1) - c;
	double a = 1.0 - c - b;
	return (3.0 * a * t + 2.0 * b) * t + c;
}

double sweets_bezier_eval(const struct sweets_bezier *curve, double x) {
	if (x <= 0.0) {
		return 0.0;
	}
	if (x >= 1.0) {
		return 1.0;
	}

	double t = x;
	for (int i = 0; i < 8; i++) {
		double err = bezier_axis(curve->x1, curve->x2, t) - x;
		if (fabs(err) < 1e-6) {
			return bezier_axis(curve->y1, curve->y2, t);
		}
		double slope = bezier_axis_slope(curve->x1, curve->x2, t);
		if (fabs(slope) < 1e-6) {
			break;
		}
		t -= err / slope;
	}

	double lo = 0.0;
	double hi = 1.0;
	t = x;
	for (int i = 0; i < 32 && lo < hi; i++) {
		double est = bezier_axis(curve->x1, curve->x2, t);
		if (fabs(est - x) < 1e-6) {
			break;
		}
		if (x > est) {
			lo = t;
		} else {
			hi = t;
		}
		t = (lo + hi) * 0.5;
	}
	return bezier_axis(curve->y1, curve->y2, t);
}
