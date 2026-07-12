#ifndef SWEETS_ANIM_BEZIER_H
#define SWEETS_ANIM_BEZIER_H

struct sweets_bezier {
	double x1;
	double y1;
	double x2;
	double y2;
};

double sweets_bezier_eval(const struct sweets_bezier *curve, double x);

#endif
